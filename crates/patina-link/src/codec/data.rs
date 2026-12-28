//! The data wire's codecs: a struct a data record holds, a trait value's offers
//! and its names, and stepping past one ([`DATA_SKIP`]).

use super::*;

/// Read a value of type `ty` (postcard) at `p` into the cells of `f` from cell `*k`
/// of the slot at `offset`: a place's three floats, a struct's fields in order, an
/// optional's tag byte and value, an enum's case and that case's values [A4, F1].
/// `patina.data.skip.<trait>(name, len, p) -> p`: past the fields of the struct a
/// trait field names, read as that struct (a name the mod doesn't know fails the
/// run) [Q2; rung 13].
pub const DATA_SKIP: &str = "patina.data.skip.";

/// `patina.data.bytes.<trait>(offer, cells) -> (bytes, len)`: a decoded trait
/// value's struct, by its offer among the mod's ([`patina_ir::lower::trait_offers`]),
/// as its canonical bytes again, for a call to another mod [lists-seams S3].
pub const DATA_BYTES: &str = "patina.data.bytes.";

/// [`patina_ir::TRAIT_NAMES`] for trait `t`: the names of the struct a value names,
/// today's first, as a list of strings (two cells each).
pub fn trait_names_fn(
    t: u16,
    prelude: &patina_sema::HostPrelude,
    m: &mut patina_ir::Module,
) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{t}", patina_ir::TRAIT_NAMES),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (name, len) = (b.param(0), b.param(1));
    let list = |b: &mut FnBuilder, items: &[(Operand, Operand)]| {
        let at = b.call_fn(
            runtime::ALLOC,
            vec![i32c(16 * items.len() as i32), i32c(8)],
            &[ValTy::I32],
        )[0];
        for (k, (p, n)) in items.iter().enumerate() {
            b.store(MemTy::I32, l(at), 16 * k as u32, p.clone());
            b.store(MemTy::I32, l(at), 16 * k as u32 + 8, n.clone());
        }
        b.ret(vec![l(at), i32c(items.len() as i32)]);
    };
    for (now, olds) in renames_of(t, prelude) {
        let d = m.data(now.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![l(name), l(len), Operand::Data(d), i32c(now.len() as i32)],
            &[ValTy::I32],
        )[0];
        let mut items = vec![(Operand::Data(d), i32c(now.len() as i32))];
        for old in &olds {
            let o = m.data(old.as_bytes().to_vec());
            items.push((Operand::Data(o), i32c(old.len() as i32)));
        }
        b.if_(l(eq), |b| list(b, &items));
    }
    list(&mut b, &[(l(name), l(len))]);
    b.finish()
}

/// The structs offering trait `t` that have old names: each name now, and its old
/// names newest first.
fn renames_of(t: u16, prelude: &patina_sema::HostPrelude) -> Vec<(String, Vec<String>)> {
    prelude
        .struct_were
        .iter()
        .filter(|(name, _)| {
            prelude
                .structs
                .iter()
                .any(|s| s.name == *name && s.traits.contains(&t))
        })
        .cloned()
        .collect()
}

/// How a decode keeps a trait value it meets: as its struct's bytes, which a call
/// through it works out each time, or decoded once into its offer and its struct's
/// cells, as a kept kind's rows hold them ([`patina_ir::DATA_OFFER`];
/// trait-values-in-data).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraitValues {
    Bytes,
    Decoded,
}

/// [`patina_ir::DATA_OFFER`] for trait `t`: `offers` are the mod's structs offering
/// it, in [`patina_ir::lower::trait_offers`]' order. The value's name compared with
/// each; the one it names decoded into cells of its own. `keys`, when the host keys
/// trait values ([`patina_ir::TRAIT_KEY`]), are the same structs' keys: a value that
/// crossed from another mod names its struct so, its fields after their length.
pub fn data_offer_fn(
    t: u16,
    offers: &[(String, Ty)],
    keys: &[String],
    m: &mut patina_ir::Module,
) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{t}", patina_ir::DATA_OFFER),
        vec![ValTy::I32; 4],
        vec![ValTy::I32, ValTy::I32],
    );
    let (name, len, bytes, n) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let names = offers.iter().map(|o| (&o.0, false));
    let keyed = keys.iter().map(|k| (k, true));
    let n_offers = offers.len().max(1);
    for (i, (written, with_length)) in names.chain(keyed).enumerate() {
        let (sname, sty) = &offers[i % n_offers];
        let d = m.data(written.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![
                l(name),
                l(len),
                Operand::Data(d),
                i32c(written.len() as i32),
            ],
            &[ValTy::I32],
        )[0];
        b.if_(l(eq), |b| {
            let width = patina_ir::lower::flat(*sty).len().max(1);
            let cells = b.call_fn(
                runtime::ALLOC,
                vec![i32c(8 * width as i32), i32c(8)],
                &[ValTy::I32],
            )[0];
            let (at, size) = (b.local(ValTy::I32), b.local(ValTy::I32));
            b.assign(at, patina_ir::Expr::Op(l(bytes)));
            b.assign(size, patina_ir::Expr::Op(l(n)));
            if with_length {
                let fields = super::read_varint32(b, at);
                b.assign(size, patina_ir::Expr::Op(l(fields)));
            }
            b.call_fn(
                &format!("{}{sname}", patina_ir::DATA_DECODE),
                vec![l(at), l(size), l(cells)],
                &[],
            );
            b.ret(vec![i32c((i % n_offers) as i32), l(cells)]);
        });
    }
    b.ret(vec![i32c(-1), i32c(0)]);
    b.finish()
}

/// [`patina_ir::TRAIT_KEY`] for trait `t`: `known` are the structs offering it the
/// mod names, each by the name a value of it carries and its key
/// (`<namespace>::<Name>`). A value naming one is keyed, its fields given their
/// length; any other is as it is (keyed already) [stage 39].
pub fn trait_key_fn(t: u16, known: &[(String, String)], m: &mut patina_ir::Module) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{t}", patina_ir::TRAIT_KEY),
        vec![ValTy::I32; 4],
        vec![ValTy::I32; 4],
    );
    let (name, len, bytes, n) = (b.param(0), b.param(1), b.param(2), b.param(3));
    for (written, key) in known {
        let d = m.data(written.as_bytes().to_vec());
        let k = m.data(key.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![
                l(name),
                l(len),
                Operand::Data(d),
                i32c(written.len() as i32),
            ],
            &[ValTy::I32],
        )[0];
        b.if_(l(eq), |b| {
            let room = b.bin32(BinOp::Add, l(n), i32c(patina_wire::CASE_MAX_LEN as i32));
            let buf = b.call_fn(runtime::ALLOC, vec![l(room), i32c(8)], &[ValTy::I32])[0];
            let wide = b.un(patina_ir::UnOp::ExtendU, ValTy::I32, l(n));
            let p = b.call_fn(super::VARINT_WRITE, vec![l(buf), l(wide)], &[ValTy::I32])[0];
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(bytes),
                len: l(n),
            });
            let end = b.bin32(BinOp::Add, l(p), l(n));
            let size = b.bin32(BinOp::Sub, l(end), l(buf));
            b.ret(vec![
                Operand::Data(k),
                i32c(key.len() as i32),
                l(buf),
                l(size),
            ]);
        });
    }
    b.ret(vec![l(name), l(len), l(bytes), l(n)]);
    b.finish()
}

/// [`DATA_BYTES`] for trait `t`: `offers` are the mod's structs offering it. An
/// offer it doesn't have gives no bytes.
pub fn data_bytes_fn(t: u16, offers: &[(String, Ty)]) -> Function {
    let mut b = FnBuilder::new(
        format!("{DATA_BYTES}{t}"),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (offer, cells) = (b.param(0), b.param(1));
    let _wire = super::data_time::data_wire();
    for (i, (_, sty)) in offers.iter().enumerate() {
        let is = b.bin32(BinOp::Eq, l(offer), i32c(i as i32));
        b.if_(l(is), |b| {
            let bytes = encode_struct(b, *sty, cells);
            b.ret(bytes);
        });
    }
    b.ret(vec![i32c(0), i32c(0)]);
    b.finish()
}

/// The canonical bytes of the struct `ty` whose cells are at `cells`, in memory of the
/// run's own: where, and how many.
fn encode_struct(b: &mut FnBuilder, ty: Ty, cells: Local) -> Vec<Operand> {
    let mut k = 0;
    let size = cells_size(b, ty, cells, 0, &mut k);
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
    let mut k = 0;
    encode_cells(b, ty, p, cells, 0, &mut k);
    let n = b.bin32(BinOp::Sub, l(p), l(buf));
    vec![l(buf), l(n)]
}

/// `patina.data.encode.<Struct>(cells) -> (bytes, len)` ([`patina_ir::DATA_ENCODE`]).
pub fn data_encoder(name: &str, ty: Ty) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{name}", patina_ir::DATA_ENCODE),
        vec![ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let cells = b.param(0);
    let _wire = super::data_time::data_wire();
    let bytes = encode_struct(&mut b, ty, cells);
    b.ret(bytes);
    b.finish()
}

/// `patina.data.decode.<Struct>(bytes, len, cells)` ([`patina_ir::DATA_DECODE`]):
/// a struct's canonical bytes into its cells, one a flat value.
pub fn data_decoder(name: &str, ty: Ty) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{name}", patina_ir::DATA_DECODE),
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![],
    );
    let (bytes, cells) = (b.param(0), b.param(2));
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(bytes)));
    let mut k = 0;
    let _wire = super::data_time::data_wire();
    decode_cells(&mut b, ty, p, cells, 0, &mut k);
    b.finish()
}

/// Whether the struct name at `name` (`len` bytes) is keyed by a namespace
/// (`<namespace>::<Name>`): another mod's struct than the schema's, its fields
/// after their length as one byte list (base-lib-4 E19). The schema's own structs
/// keep their bare name, which holds no `:`.
pub fn keyed(b: &mut FnBuilder, name: Local, len: Local) -> Local {
    let found = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let past = b.bin32(BinOp::GeS, l(i), l(len));
        b.emit(patina_ir::Inst::BrIf(l(past), 1));
        let at = b.bin32(BinOp::Add, l(name), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        let colon = b.bin32(BinOp::Eq, l(c), i32c(b':' as i32));
        b.assign(found, patina_ir::Expr::Op(l(colon)));
        b.emit(patina_ir::Inst::BrIf(l(colon), 1));
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(patina_ir::Inst::Br(0));
    });
    found
}

/// [`DATA_SKIP`] for trait `t`: `offers` are the mod's structs offering it. Each
/// is read into scratch cells, only to find where it ends. Another mod's struct,
/// keyed by its namespace, is stepped past by its fields' length, on an engine that
/// `delimited` them so (E19).
pub fn data_skipper(
    t: u16,
    offers: &[(String, Ty)],
    delimited: bool,
    m: &mut patina_ir::Module,
) -> Function {
    let mut b = FnBuilder::new(
        format!("{DATA_SKIP}{t}"),
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (name, nlen, start) = (b.param(0), b.param(1), b.param(2));
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(start)));
    let _wire = super::data_time::data_wire();
    for (sname, sty) in offers {
        let d = m.data(sname.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![l(name), l(nlen), Operand::Data(d), i32c(sname.len() as i32)],
            &[ValTy::I32],
        )[0];
        let width = patina_ir::lower::flat(*sty).len().max(1) as i32;
        b.if_(l(eq), |b| {
            let scratch = b.call_fn(
                runtime::ALLOC,
                vec![i32c(8 * width), i32c(8)],
                &[ValTy::I32],
            )[0];
            let mut k = 0;
            decode_cells(b, *sty, p, scratch, 0, &mut k);
            b.ret(vec![l(p)]);
        });
    }
    if delimited {
        let other = keyed(&mut b, name, nlen);
        b.if_(l(other), |b| {
            let n = read_varint32(b, p);
            advance(b, p, l(n));
            b.ret(vec![l(p)]);
        });
    }
    let why = "a data record holds a struct this mod doesn't know";
    let d = m.data(why.as_bytes().to_vec());
    b.call_fn(
        crate::entries::FAIL_HERE,
        vec![Operand::Data(d), i32c(why.len() as i32)],
        &[],
    );
    b.ret(vec![l(p)]);
    b.finish()
}
