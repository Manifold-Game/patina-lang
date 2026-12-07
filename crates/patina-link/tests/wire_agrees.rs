//! The core's generated encoder and decoder (`patina_link::wire`) agree with the
//! `patina-wire` crate, byte for byte, on random values of every core type: the
//! module's code is run on wasmi, fed bytes the crate wrote, and its answer read
//! back with the crate.
//!
//! For each type the module has three exports:
//!
//! - `enc` takes the value's flat machine values and writes them (scalars, whose
//!   flat values a test can hand over);
//! - `dec` reads bytes into flat values and says where it stopped;
//! - `echo` reads bytes into flat values and writes them again, as a call's callee
//!   does with its arguments and its result.
//!
//! Each export also gives the bytes it reserved (`room`, `sized`), which must hold
//! what it wrote.

use std::collections::BTreeMap;

use patina_host::types::{FlatDecl, ReprDecl, Slot, WirePart};
use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::lower::flat;
use patina_ir::{BinOp, Export, Expr, Local, Module, ValTy, runtime};
use patina_link::wire;
use patina_sema::ty::{PayloadTy, StructTy};
use patina_sema::{HostTy, Repr, Ty};
use patina_wire::{Reader, Wire, Writer, to_bytes};
use patina_wire_derive::Wire;
use wasmi::{Engine, Linker, Memory, Store, Val};

/// How many random values each type is tried with.
const ROUNDS: usize = 300;

/// A small deterministic generator: the same values every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Small numbers of both signs most often, then the extremes and anything.
    fn int(&mut self) -> i64 {
        match self.below(6) {
            0 => i64::MIN + self.below(3) as i64,
            1 => i64::MAX - self.below(3) as i64,
            2 | 3 => self.below(400) as i64 - 200,
            _ => self.next() as i64,
        }
    }
    fn float(&mut self) -> f64 {
        match self.below(4) {
            0 => (self.below(2000) as f64 - 1000.0) / 8.0,
            1 => [0.0, -0.0, f64::INFINITY, f64::MIN_POSITIVE, f64::MAX][self.below(5) as usize],
            _ => {
                let f = f64::from_bits(self.next());
                if f.is_nan() { 1.25 } else { f }
            }
        }
    }
    fn text(&mut self) -> String {
        let n = self.below(12);
        (0..n)
            .map(|_| ['a', 'z', ' ', 'é', '名', '0'][self.below(6) as usize])
            .collect()
    }
}

#[derive(Wire, Debug, Clone, PartialEq)]
struct Order {
    count: i64,
    item: String,
    weight: f64,
    fragile: bool,
}

#[derive(Wire, Debug, Clone, PartialEq)]
enum BuyError {
    SoldOut,
    TooPoor { need: i64 },
    Wrong { what: String, ok: bool },
}

#[derive(Wire, Debug, Clone, PartialEq)]
struct Basket {
    tags: Vec<String>,
    best: Option<i64>,
    counts: Vec<i64>,
}

fn order_ty() -> Ty {
    Ty::strukt(StructTy {
        name: "Order".into(),
        fields: vec![
            ("count".into(), Ty::Int),
            ("item".into(), Ty::Str),
            ("weight".into(), Ty::Float),
            ("fragile".into(), Ty::Bool),
        ],
        unique: false,
        host: false,
    })
}

fn buy_error_ty() -> Ty {
    Ty::payload(PayloadTy {
        name: "BuyError".into(),
        cases: vec![
            ("sold_out".into(), vec![]),
            ("too_poor".into(), vec![("need".into(), Ty::Int)]),
            (
                "wrong".into(),
                vec![("what".into(), Ty::Str), ("ok".into(), Ty::Bool)],
            ),
        ],
    })
}

fn basket_ty() -> Ty {
    Ty::strukt(StructTy {
        name: "Basket".into(),
        fields: vec![
            ("tags".into(), Ty::list(Ty::Str)),
            ("best".into(), Ty::opt(Ty::Int)),
            ("counts".into(), Ty::list(Ty::Int)),
        ],
        unique: false,
        host: false,
    })
}

/// A host type of the flat layout `slots`, written as `wire` says.
fn host_ty(word: &str, slots: &[Slot], wire: &[WirePart]) -> Ty {
    let decl = ReprDecl::Flat(FlatDecl {
        name: Some(word.into()),
        slots: slots.to_vec(),
        wire: Some(wire.to_vec()),
        ..FlatDecl::default()
    });
    let repr = Repr::of(word, Some(&decl)).expect("a flat layout");
    Ty::Host(HostTy { id: 0, repr })
}

/// Manifold's point, its item stack, and a layout of every other part.
fn hosts() -> [Ty; 3] {
    use Slot::*;
    use WirePart::*;
    [
        host_ty("point", &[F64, F64, F64], &[Float, Float, Float]),
        host_ty("stack", &[I32, I32, I32, I64], &[Handle, Text, Int]),
        host_ty(
            "mixed",
            &[F64, I64, I32, I64, F64, F64, I32],
            &[Float, Varint, Bool, Int, Float, Float, Varint],
        ),
    ]
}

/// A function of the module that reserves room for a value of `ty` held in `vals`
/// and writes it: gives the bytes, their length and the room reserved.
fn write_back(b: &mut FnBuilder, ty: Ty, vals: &[Local]) -> Vec<patina_ir::Operand> {
    let mut extra = Vec::new();
    let fixed = wire::sized(b, ty, vals, &mut 0, &mut extra);
    let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
    for x in extra {
        b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(x)));
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let q = b.set(ValTy::I32, Expr::Op(l(buf)));
    wire::encode(b, ty, vals, &mut 0, q);
    let len = b.bin32(BinOp::Sub, l(q), l(buf));
    vec![l(buf), l(len), l(size)]
}

/// `enc<i>`, `dec<i>` and `echo<i>` for `ty`.
fn exports(m: &mut Module, i: usize, ty: Ty) {
    let types = flat(ty);
    let room = vec![ValTy::I32; 3];

    let mut b = FnBuilder::new(format!("enc{i}"), types.clone(), room.clone());
    let vals: Vec<Local> = (0..types.len()).map(|j| b.param(j)).collect();
    let out = write_back(&mut b, ty, &vals);
    b.ret(out);
    m.functions.push(b.finish());

    let mut results = types.clone();
    results.push(ValTy::I32);
    let mut b = FnBuilder::new(format!("dec{i}"), vec![ValTy::I32], results);
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let outs: Vec<Local> = types.iter().map(|t| b.local(*t)).collect();
    wire::decode(&mut b, ty, &outs, &mut 0, p);
    let mut rets: Vec<_> = outs.iter().map(|o| l(*o)).collect();
    rets.push(l(p));
    b.ret(rets);
    m.functions.push(b.finish());

    let mut b = FnBuilder::new(format!("echo{i}"), vec![ValTy::I32], room);
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let outs: Vec<Local> = types.iter().map(|t| b.local(*t)).collect();
    wire::decode(&mut b, ty, &outs, &mut 0, p);
    let out = write_back(&mut b, ty, &outs);
    b.ret(out);
    m.functions.push(b.finish());

    for name in ["enc", "dec", "echo"] {
        m.exports.push(Export {
            name: format!("{name}{i}"),
            func: format!("{name}{i}"),
        });
    }
}

/// The types under test, in export order.
fn types() -> Vec<Ty> {
    vec![
        Ty::Int,
        Ty::Float,
        Ty::Bool,
        Ty::Str,
        Ty::Enum(0),
        Ty::opt(Ty::Enum(0)),
        Ty::opt(Ty::Int),
        order_ty(),
        buy_error_ty(),
        Ty::list(Ty::Int),
        Ty::list(Ty::Str),
        Ty::map(Ty::Str, Ty::Int),
        Ty::list(Ty::opt(Ty::Int)),
        Ty::opt(buy_error_ty()),
        basket_ty(),
        Ty::Time,
    ]
    .into_iter()
    .chain(hosts())
    .collect()
}

struct Run {
    store: Store<()>,
    instance: wasmi::Instance,
    memory: Memory,
}

impl Run {
    fn new() -> Run {
        let mut m = Module::new();
        m.functions.extend(runtime::functions());
        m.functions.push(patina_link::codec::varint_read());
        m.functions.push(patina_link::codec::varint_write());
        for (i, ty) in types().into_iter().enumerate() {
            exports(&mut m, i, ty);
        }
        m.exports.push(Export {
            name: "alloc".into(),
            func: runtime::ALLOC.into(),
        });
        let options = patina_wasm::AssembleOptions {
            producer: "wire-agrees",
            debug_section: "wire-agrees.debug",
        };
        let core = patina_wasm::assemble(&m, &options).expect("assembles");
        let engine = Engine::default();
        let module = wasmi::Module::new(&engine, &core.bytes[..]).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let instance = Linker::new(&engine)
            .instantiate_and_start(&mut store, &module)
            .expect("instantiates");
        let memory = instance.get_memory(&store, "memory").expect("memory");
        Run {
            store,
            instance,
            memory,
        }
    }

    fn call(&mut self, name: &str, args: &[Val], results: &[ValTy]) -> Vec<Val> {
        let f = self.instance.get_func(&self.store, name).expect(name);
        let mut out: Vec<Val> = results.iter().map(|t| zero(*t)).collect();
        f.call(&mut self.store, args, &mut out).expect(name);
        out
    }

    /// `bytes` in the module's memory: where.
    fn give(&mut self, bytes: &[u8]) -> i32 {
        let n = bytes.len().max(1) as i32;
        let at = i32_of(&self.call("alloc", &[Val::I32(n), Val::I32(8)], &[ValTy::I32])[0]);
        self.memory
            .write(&mut self.store, at as u32 as usize, bytes)
            .expect("written");
        at
    }

    fn read(&self, at: i32, len: i32) -> Vec<u8> {
        let mut out = vec![0; len as usize];
        self.memory
            .read(&self.store, at as u32 as usize, &mut out)
            .expect("read");
        out
    }

    /// What a call answering `(bytes, len, room)` wrote, checked against its room.
    fn written(&self, out: &[Val]) -> Vec<u8> {
        let (at, len, room) = (i32_of(&out[0]), i32_of(&out[1]), i32_of(&out[2]));
        assert!(len <= room, "wrote {len} bytes in a room of {room}");
        self.read(at, len)
    }

    /// The module reads `bytes` as type `i`, and writes them again unchanged.
    fn echoes(&mut self, i: usize, bytes: &[u8]) {
        let at = self.give(bytes);
        let out = self.call(&format!("echo{i}"), &[Val::I32(at)], &[ValTy::I32; 3]);
        assert_eq!(self.written(&out), bytes, "type {i} echoes {bytes:02x?}");
    }

    /// The module writes the flat values `vals` of type `i` as `bytes`, and reads
    /// `bytes` back as `vals`, to their end.
    fn agrees(&mut self, i: usize, vals: &[Val], bytes: &[u8]) {
        let out = self.call(&format!("enc{i}"), vals, &[ValTy::I32; 3]);
        assert_eq!(self.written(&out), bytes, "type {i} writes {vals:?}");
        let ty = types()[i];
        let mut results = flat(ty);
        results.push(ValTy::I32);
        let at = self.give(bytes);
        let back = self.call(&format!("dec{i}"), &[Val::I32(at)], &results);
        let (end, read) = back.split_last().expect("an end");
        assert_eq!(
            i32_of(end) - at,
            bytes.len() as i32,
            "type {i} reads to the end"
        );
        for (a, b) in read.iter().zip(vals) {
            assert_eq!(bits(a), bits(b), "type {i} reads {bytes:02x?}");
        }
        self.echoes(i, bytes);
    }
}

fn zero(t: ValTy) -> Val {
    match t {
        ValTy::I32 => Val::I32(0),
        ValTy::I64 => Val::I64(0),
        ValTy::F64 => Val::from(0f64),
        ValTy::F32 => Val::from(0f32),
    }
}

fn i32_of(v: &Val) -> i32 {
    v.i32().expect("an i32")
}

/// A machine value as bits, so a float compares exactly (`-0.0` apart from `0.0`).
fn bits(v: &Val) -> u64 {
    match v {
        Val::I32(x) => *x as u32 as u64,
        Val::I64(x) => *x as u64,
        Val::F64(x) => x.to_bits(),
        other => panic!("{other:?}"),
    }
}

fn bytes_of(f: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::new();
    f(&mut w);
    w.into_bytes()
}

#[test]
fn scalars_agree() {
    let mut run = Run::new();
    let mut rng = Rng(0x5eed_0001);
    for _ in 0..ROUNDS {
        let v = rng.int();
        run.agrees(0, &[Val::I64(v)], &to_bytes(&v));
        let f = rng.float();
        run.agrees(1, &[Val::from(f)], &to_bytes(&f));
        let t = rng.float();
        run.agrees(15, &[Val::from(t)], &to_bytes(&t));
        let b = rng.below(2) == 1;
        run.agrees(2, &[Val::I32(i32::from(b))], &to_bytes(&b));
        let case = rng.below(1000) as u32;
        let case_bytes = bytes_of(|w| w.case(case));
        run.agrees(4, &[Val::I32(case as i32)], &case_bytes);
        // `T?` of an enum without values: its case, or none as `u32::MAX`.
        run.agrees(5, &[Val::I32(case as i32)], &case_bytes);
        let some = rng.below(2) == 1;
        let opt = some.then_some(v);
        run.agrees(
            6,
            &[
                Val::I32(i32::from(some)),
                Val::I64(if some { v } else { 0 }),
            ],
            &to_bytes(&opt),
        );
    }
    run.agrees(
        5,
        &[Val::I32(-1)],
        &bytes_of(|w| w.case(patina_wire::NONE_CASE)),
    );
    // Patina reads any byte but 0 as true, and writes 1.
    run.echoes(2, &[0x01]);
    let at = run.give(&[0x07]);
    let back = run.call("dec2", &[Val::I32(at)], &[ValTy::I32, ValTy::I32]);
    assert_eq!(i32_of(&back[0]), 1);
}

#[test]
fn composites_agree() {
    let mut run = Run::new();
    let mut rng = Rng(0x5eed_0002);
    for _ in 0..ROUNDS {
        run.echoes(3, &to_bytes(&rng.text()));

        let order = Order {
            count: rng.int(),
            item: rng.text(),
            weight: rng.float(),
            fragile: rng.below(2) == 0,
        };
        run.echoes(7, &to_bytes(&order));

        let err = match rng.below(3) {
            0 => BuyError::SoldOut,
            1 => BuyError::TooPoor { need: rng.int() },
            _ => BuyError::Wrong {
                what: rng.text(),
                ok: rng.below(2) == 0,
            },
        };
        run.echoes(8, &to_bytes(&err));
        run.echoes(13, &to_bytes(&(rng.below(2) == 0).then_some(err)));

        let n = rng.below(6) as usize;
        let ints: Vec<i64> = (0..n).map(|_| rng.int()).collect();
        run.echoes(9, &to_bytes(&ints));
        let texts: Vec<String> = (0..n).map(|_| rng.text()).collect();
        run.echoes(10, &to_bytes(&texts));
        let map: BTreeMap<String, i64> = (0..n).map(|_| (rng.text(), rng.int())).collect();
        run.echoes(11, &to_bytes(&map));
        let opts: Vec<Option<i64>> = (0..n)
            .map(|_| (rng.below(2) == 0).then(|| rng.int()))
            .collect();
        run.echoes(12, &to_bytes(&opts));

        let basket = Basket {
            tags: texts,
            best: (rng.below(2) == 0).then(|| rng.int()),
            counts: ints,
        };
        run.echoes(14, &to_bytes(&basket));
    }
}

/// A map keeps the order its entries came in, whatever their keys' order: a
/// Patina map is an insertion-ordered sequence, and the crate reads one in any
/// order.
#[test]
fn a_map_keeps_its_order() {
    let mut run = Run::new();
    let bytes = bytes_of(|w| {
        w.length(2);
        w.text("b");
        w.int(1);
        w.text("a");
        w.int(2);
    });
    run.echoes(11, &bytes);
    let read: BTreeMap<String, i64> = BTreeMap::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(read.len(), 2);
}

/// A host's own value type is written as its profile's `wire` says, each part as
/// the crate writes it: a run of floats stored at its offsets, a 32-bit handle and
/// a 64-bit varint, text as text.
#[test]
fn host_types_agree() {
    let mut run = Run::new();
    let mut rng = Rng(0x5eed_0003);
    for _ in 0..ROUNDS {
        let (x, y, z) = (rng.float(), rng.float(), rng.float());
        run.agrees(
            16,
            &[Val::from(x), Val::from(y), Val::from(z)],
            &to_bytes(&(x, y, z)),
        );

        let (handle, kind, count) = (rng.below(1 << 20) as i32, rng.text(), rng.int());
        let bytes = bytes_of(|w| {
            w.varint(handle as u64);
            w.text(&kind);
            w.int(count);
        });
        run.echoes(17, &bytes);

        let (a, id, flag, n, b, c, small) = (
            rng.float(),
            rng.next() as i64,
            rng.below(2) == 0,
            rng.int(),
            rng.float(),
            rng.float(),
            rng.below(1 << 31) as i32,
        );
        let bytes = bytes_of(|w| {
            w.float(a);
            w.varint(id as u64);
            w.bool(flag);
            w.int(n);
            w.float(b);
            w.float(c);
            w.varint(small as u32 as u64);
        });
        let vals = [
            Val::from(a),
            Val::I64(id),
            Val::I32(i32::from(flag)),
            Val::I64(n),
            Val::from(b),
            Val::from(c),
            Val::I32(small),
        ];
        run.agrees(18, &vals, &bytes);
    }
}
