//! A map's entries in this run's memory [A5]: rows of one width side by side, in
//! the order they were put in. A row is its key's flat values (an int's one, a
//! string's pointer and length, a narrowed handle's five) and then its value's, eight bytes
//! each ([`crate::lower::map_stride`]). A var holding a
//! map keeps where its rows are and how many there are; none (0) is an empty map
//! no row was ever put in.
//!
//! Twenty-four bytes before the rows say how many rows there is room for, whether a
//! loop is reading them, and, for rows decoded from a part, which row is the first a
//! run changed and where each decoded row's bytes are; then the rows' index, and how
//! many rows lookups have looked at one by one ([`HEADER`]). A change is made in
//! place when the rows are not being read and there is room; else it is made in new
//! rows (the old ones stay as they were for the loop that reads them), with room to
//! grow. So a loop over the map reads the rows it began with, whatever its body does
//! to the map, and a run that changes the map many times copies it rarely.
//!
//! Writing the map back into its part, the rows before the first changed one are
//! the bytes they were decoded from, copied: a run that adds an entry encodes that
//! entry alone, and one that takes one out encodes the rows after it.
//!
//! **Finding a key.** A map of fewer than [`SMALL`] rows is looked through row by
//! row. A larger one gets an index once lookups have looked at twice its rows one
//! by one (so a run that looks up a key or two pays what a look through costs, and
//! one that looks up many pays for one index): an open-addressing table of row
//! numbers by the key's hash, at most half full ([`INDEX`]). Rows added since are
//! put in it at the next lookup; new rows made by [`ROOM`] take it with them (their
//! rows are numbered as before); [`CUT`] moves rows, so it drops it. The index is
//! this run's memory only: what a part saves is the rows, so the saved form is what
//! it was. Its hash is arithmetic on the key, the same on every machine.
//!
//! These functions are in a module only when its code calls them ([`used`]): a
//! mod with no map carries none of them.

use std::collections::BTreeSet;

use patina_sema::Ty;

use crate::build::{FnBuilder, i32c, i64c, l};
use crate::frame::FrameLayout;
use crate::{BinOp, Callee, Expr, Function, Inst, Local, MemTy, UnOp, ValTy, runtime};

/// The bytes before a map's rows: how many rows there is room for ([`CAP_AT`]),
/// whether a loop reads them ([`READ_AT`], 1 when one does), the first row a run
/// changed since they were decoded ([`LOW_AT`]), where the decoded rows' bytes are
/// ([`TABLE_AT`]: the address of each row's first byte in the part the run started
/// from, and one past the last; 0 for rows not decoded from a part), the rows'
/// index ([`INDEX_AT`], 0 for none) and the rows lookups have looked at one by one
/// since the rows last had one ([`SCANNED_AT`]). Each a `u32`, from the header's
/// start (`rows - HEADER`).
pub const HEADER: i32 = 24;
pub const CAP_AT: u32 = 0;
pub const READ_AT: u32 = 4;
pub const LOW_AT: u32 = 8;
pub const TABLE_AT: u32 = 12;
pub const INDEX_AT: u32 = 16;
pub const SCANNED_AT: u32 = 20;
const _: () =
    assert!(LOW_AT + 4 == TABLE_AT && INDEX_AT + 4 == SCANNED_AT && INDEX_AT.is_multiple_of(8));

/// Below this many rows a lookup looks at each: an index would not be faster.
pub const SMALL: i32 = 8;

/// An index: `mask` (its slots less one, a power of two less one) and `covered`
/// (how many rows, from the first, it holds), each a `u32`, then its slots, a `u32`
/// each: a row's number plus one, 0 for none.
pub const INDEX_MASK_AT: u32 = 0;
pub const INDEX_COVERED_AT: u32 = 4;
pub const INDEX_SLOTS_AT: u32 = 8;

/// `find(rows, n, stride, key) -> at`: the row whose key is `key`, or -1.
pub const FIND: &str = "patina.map.find";
/// `find_text(rows, n, stride, ptr, len) -> at`: the row whose string key has
/// these bytes, or -1 [rung 13].
pub const FIND_TEXT: &str = "patina.map.find_text";
/// `find_narrowed(rows, n, stride, high, low) -> at`: the row whose narrowed-handle key has
/// this lasting id, or -1 [rung 13].
pub const FIND_NARROWED: &str = "patina.map.find_narrowed";
/// `find_entity(rows, n, stride, id) -> at`: the row whose entity key has this
/// lasting id, or -1 [lang-core-4].
pub const FIND_ENTITY: &str = "patina.map.find_entity";
/// `index(rows, n, stride) -> index`: the rows' index of int keys, holding all `n`
/// rows: made, grown or caught up.
pub const INDEX: &str = "patina.map.index";
/// [`INDEX`] for string keys.
pub const INDEX_TEXT: &str = "patina.map.index_text";
/// [`INDEX`] for narrowed-handle keys (a player's, on Manifold).
pub const INDEX_NARROWED: &str = "patina.map.index_narrowed";
/// [`INDEX`] for entity keys.
pub const INDEX_ENTITY: &str = "patina.map.index_entity";
/// `hash_text(ptr, len) -> hash`: a string's bytes hashed.
pub const HASH_TEXT: &str = "patina.map.hash_text";
/// `room(rows, n, stride, extra) -> rows`: the rows, this run's to change in
/// place, with room for `extra` more after them: the same rows when they are,
/// else new ones holding them.
pub const ROOM: &str = "patina.map.room";
/// `cut(rows, n, stride, at) -> rows`: [`ROOM`]'s rows with row `at` taken out,
/// the rows after it one place down.
pub const CUT: &str = "patina.map.cut";
/// `column(rows, n, stride, offset, width, out) -> list`: `width` bytes at
/// `offset` of each row, in a list of rows `out` bytes apart.
pub const COLUMN: &str = "patina.map.column";

/// The odd constant a key is multiplied by to hash it (2^64 over the golden ratio):
/// the product's high half is spread over every bit of the key.
const GOLDEN: i64 = 0x9E37_79B9_7F4A_7C15_u64 as i64;
/// Another odd constant, to mix a narrowed handle's two halves.
const MIX: i64 = 0xC2B2_AE3D_27D4_EB4F_u64 as i64;
/// FNV-1a's start and prime, for a string's bytes.
const FNV_START: i64 = 0xCBF2_9CE4_8422_2325_u64 as i64;
const FNV_PRIME: i64 = 0x0000_0100_0000_01B3;

/// Every map function.
pub fn functions() -> Vec<Function> {
    vec![
        find(Kind::Int),
        find(Kind::Text),
        find(Kind::Narrowed),
        find(Kind::Entity),
        index(Kind::Int),
        index(Kind::Text),
        index(Kind::Narrowed),
        index(Kind::Entity),
        hash_text(),
        room(),
        cut(),
        column(),
    ]
}

/// The map functions that `fns` call, for a module to carry: those named, and
/// what they call.
pub fn used(fns: &[Function]) -> Vec<Function> {
    let mut called = BTreeSet::new();
    for f in fns {
        let mut lists: Vec<&[Inst]> = vec![&f.body];
        while let Some(list) = lists.pop() {
            for i in list {
                match i {
                    Inst::Call {
                        callee: Callee::Func(name),
                        ..
                    } if name.starts_with("patina.map.") => {
                        called.insert(name.clone());
                    }
                    Inst::Block(b) | Inst::Loop(b) => lists.push(b),
                    Inst::If {
                        then, otherwise, ..
                    } => {
                        lists.push(then);
                        lists.push(otherwise);
                    }
                    _ => {}
                }
            }
        }
    }
    // `cut` makes its rows with `room`; each `find` makes its index, and a string's
    // hashes its bytes.
    let needs = [
        (CUT, ROOM),
        (FIND, INDEX),
        (FIND_TEXT, INDEX_TEXT),
        (FIND_TEXT, HASH_TEXT),
        (INDEX_TEXT, HASH_TEXT),
        (FIND_NARROWED, INDEX_NARROWED),
        (FIND_ENTITY, INDEX_ENTITY),
    ];
    for (f, needed) in needs {
        if called.contains(f) {
            called.insert(needed.to_string());
        }
    }
    functions()
        .into_iter()
        .filter(|f| called.contains(&f.name))
        .collect()
}

/// What a map's keys are, for finding one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An int (or anything else kept as one `i64`): the row's first cell.
    Int,
    /// A string: its pointer and length, the row's first two cells.
    Text,
    /// The narrowed handle (Manifold's player): five values, whose lasting id is the
    /// second and third.
    Narrowed,
    /// An entity: its handle and its lasting id, the row's second cell, which is
    /// what is compared [lang-core-4].
    Entity,
}

impl Kind {
    fn find(self) -> &'static str {
        match self {
            Kind::Int => FIND,
            Kind::Text => FIND_TEXT,
            Kind::Narrowed => FIND_NARROWED,
            Kind::Entity => FIND_ENTITY,
        }
    }

    fn index(self) -> &'static str {
        match self {
            Kind::Int => INDEX,
            Kind::Text => INDEX_TEXT,
            Kind::Narrowed => INDEX_NARROWED,
            Kind::Entity => INDEX_ENTITY,
        }
    }

    /// The key's parameters after `rows, n, stride`.
    fn key_params(self) -> Vec<ValTy> {
        match self {
            Kind::Int | Kind::Entity => vec![ValTy::I64],
            Kind::Text => vec![ValTy::I32, ValTy::I32],
            Kind::Narrowed => vec![ValTy::I64, ValTy::I64],
        }
    }

    /// The key at `row` read as `key_params` holds one.
    fn read(self, b: &mut FnBuilder, row: Local) -> Vec<Local> {
        match self {
            Kind::Int => vec![b.load(MemTy::I64, l(row), 0)],
            Kind::Entity => vec![b.load(MemTy::I64, l(row), 8)],
            Kind::Text => vec![b.load(MemTy::I32, l(row), 0), b.load(MemTy::I32, l(row), 8)],
            Kind::Narrowed => vec![
                b.load(MemTy::I64, l(row), 8),
                b.load(MemTy::I64, l(row), 16),
            ],
        }
    }

    /// Whether the key at `row` is `key`, as an `i32`.
    fn same(self, b: &mut FnBuilder, row: Local, key: &[Local]) -> Local {
        match self {
            Kind::Int => {
                let k = b.load(MemTy::I64, l(row), 0);
                b.bin64(BinOp::Eq, l(k), l(key[0]))
            }
            Kind::Entity => {
                let k = b.load(MemTy::I64, l(row), 8);
                b.bin64(BinOp::Eq, l(k), l(key[0]))
            }
            Kind::Text => {
                let kp = b.load(MemTy::I32, l(row), 0);
                let kl = b.load(MemTy::I32, l(row), 8);
                b.call_fn(
                    runtime::STR_EQ,
                    vec![l(kp), l(kl), l(key[0]), l(key[1])],
                    &[ValTy::I32],
                )[0]
            }
            Kind::Narrowed => {
                let h = b.load(MemTy::I64, l(row), 8);
                let lo = b.load(MemTy::I64, l(row), 16);
                let sh = b.bin64(BinOp::Eq, l(h), l(key[0]));
                let sl = b.bin64(BinOp::Eq, l(lo), l(key[1]));
                b.bin32(BinOp::And, l(sh), l(sl))
            }
        }
    }

    /// `key`'s hash, an `i32`.
    fn hash(self, b: &mut FnBuilder, key: &[Local]) -> Local {
        match self {
            Kind::Int | Kind::Entity => spread(b, key[0]),
            Kind::Text => b.call_fn(HASH_TEXT, vec![l(key[0]), l(key[1])], &[ValTy::I32])[0],
            Kind::Narrowed => {
                let low = b.bin64(BinOp::Mul, l(key[1]), i64c(MIX));
                let both = b.bin64(BinOp::Xor, l(key[0]), l(low));
                spread(b, both)
            }
        }
    }
}

/// The high half of `x` times [`GOLDEN`], as an `i32`.
fn spread(b: &mut FnBuilder, x: Local) -> Local {
    let m = b.bin64(BinOp::Mul, l(x), i64c(GOLDEN));
    let hi = b.bin64(BinOp::ShrU, l(m), i64c(32));
    b.un(UnOp::Wrap, ValTy::I64, l(hi))
}

/// `find`, `find_text` or `find_narrowed`: the row whose key is the one given, or -1.
fn find(kind: Kind) -> Function {
    let mut params = vec![ValTy::I32, ValTy::I32, ValTy::I32];
    params.extend(kind.key_params());
    let mut b = FnBuilder::new(kind.find(), params, vec![ValTy::I32]);
    let (rows, n, stride) = (b.param(0), b.param(1), b.param(2));
    let key: Vec<Local> = (3..3 + kind.key_params().len())
        .map(|i| b.param(i))
        .collect();
    // A small map: looked through, as a map always was, behind this one test.
    let small = b.bin32(BinOp::LtS, l(n), i32c(SMALL));
    b.if_(l(small), |b| {
        look_through(b, kind, rows, n, stride, &key, None)
    });
    let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
    let index = b.load(MemTy::I32, l(header), INDEX_AT);
    // No index yet: looked through while lookups have looked at fewer than twice
    // its rows, counting them.
    let none = b.un(UnOp::Eqz, ValTy::I32, l(index));
    b.if_(l(none), |b| {
        let scanned = b.load(MemTy::I32, l(header), SCANNED_AT);
        let twice = b.bin32(BinOp::Add, l(n), l(n));
        let few = b.bin32(BinOp::LtU, l(scanned), l(twice));
        b.if_(l(few), |b| {
            look_through(b, kind, rows, n, stride, &key, Some((header, scanned)))
        });
    });
    // The index, holding every row: as it is when it does, else made or caught up.
    let index = b.set(ValTy::I32, Expr::Op(l(index)));
    let stale = b.set(ValTy::I32, Expr::Op(i32c(1)));
    let some = b.bin32(BinOp::Ne, l(index), i32c(0));
    b.if_(l(some), |b| {
        let covered = b.load(MemTy::I32, l(index), INDEX_COVERED_AT);
        b.assign(stale, Expr::Bin(BinOp::Ne, ValTy::I32, l(covered), l(n)));
    });
    b.if_(l(stale), |b| {
        let made = b.call_fn(kind.index(), vec![l(rows), l(n), l(stride)], &[ValTy::I32])[0];
        b.assign(index, Expr::Op(l(made)));
    });
    // Probe from the key's slot until its row, or an empty slot.
    let mask = b.load(MemTy::I32, l(index), INDEX_MASK_AT);
    let h = kind.hash(&mut b, &key);
    let at = b.bin32(BinOp::And, l(h), l(mask));
    b.loop_(|b| {
        let off = b.bin32(BinOp::Mul, l(at), i32c(4));
        let addr = b.bin32(BinOp::Add, l(index), l(off));
        let slot = b.load(MemTy::I32, l(addr), INDEX_SLOTS_AT);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(slot));
        b.if_(l(empty), |b| b.ret(vec![i32c(-1)]));
        let r = b.bin32(BinOp::Sub, l(slot), i32c(1));
        let held = b.bin32(BinOp::LtU, l(r), l(n));
        b.if_(l(held), |b| {
            let off = b.bin32(BinOp::Mul, l(r), l(stride));
            let row = b.bin32(BinOp::Add, l(rows), l(off));
            let same = kind.same(b, row, &key);
            b.if_(l(same), |b| b.ret(vec![l(r)]));
        });
        let next = b.bin32(BinOp::Add, l(at), i32c(1));
        b.assign(at, Expr::Bin(BinOp::And, ValTy::I32, l(next), l(mask)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(-1)]);
    b.finish()
}

/// Look through the rows one by one and give the key's row, or -1. `counting` (a
/// large map with no index, so not empty): the header and the rows lookups had
/// looked at, to which this lookup's are added; its loop walks a pointer to the end
/// of the rows (four operators a row fewer than a count beside it), and the row's
/// number is worked out once, when its key is found.
fn look_through(
    b: &mut FnBuilder,
    kind: Kind,
    rows: Local,
    n: Local,
    stride: Local,
    key: &[Local],
    counting: Option<(Local, Local)>,
) {
    let Some((header, before)) = counting else {
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let row = b.set(ValTy::I32, Expr::Op(l(rows)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let same = kind.same(b, row, key);
            b.if_(l(same), |b| b.ret(vec![l(i)]));
            b.assign(row, Expr::Bin(BinOp::Add, ValTy::I32, l(row), l(stride)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![i32c(-1)]);
        return;
    };
    let row = b.set(ValTy::I32, Expr::Op(l(rows)));
    let bytes = b.bin32(BinOp::Mul, l(n), l(stride));
    let end = b.bin32(BinOp::Add, l(rows), l(bytes));
    b.loop_(|b| {
        let same = kind.same(b, row, key);
        b.if_(l(same), |b| {
            let off = b.bin32(BinOp::Sub, l(row), l(rows));
            let i = b.bin32(BinOp::DivU, l(off), l(stride));
            let looked = b.bin32(BinOp::Add, l(before), l(i));
            let looked = b.bin32(BinOp::Add, l(looked), i32c(1));
            b.store(MemTy::I32, l(header), SCANNED_AT, l(looked));
            b.ret(vec![l(i)]);
        });
        b.assign(row, Expr::Bin(BinOp::Add, ValTy::I32, l(row), l(stride)));
        let more = b.bin32(BinOp::LtU, l(row), l(end));
        b.emit(Inst::BrIf(l(more), 0));
    });
    let looked = b.bin32(BinOp::Add, l(before), l(n));
    b.store(MemTy::I32, l(header), SCANNED_AT, l(looked));
    b.ret(vec![i32c(-1)]);
}

/// `index`, `index_text` or `index_narrowed`: the rows' index holding all `n` rows.
/// One that would be more than half full is made anew, four times the rows' slots
/// (at least sixteen); then the rows it does not hold yet are put in it.
fn index(kind: Kind) -> Function {
    let mut b = FnBuilder::new(
        kind.index(),
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride) = (b.param(0), b.param(1), b.param(2));
    let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
    let index = b.load(MemTy::I32, l(header), INDEX_AT);
    let covered = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let slots = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let some = b.bin32(BinOp::Ne, l(index), i32c(0));
    b.if_(l(some), |b| {
        b.assign(
            covered,
            Expr::Load {
                ty: MemTy::I32,
                addr: l(index),
                offset: INDEX_COVERED_AT,
            },
        );
        let mask = b.load(MemTy::I32, l(index), INDEX_MASK_AT);
        b.assign(slots, Expr::Bin(BinOp::Add, ValTy::I32, l(mask), i32c(1)));
    });
    let twice = b.bin32(BinOp::Add, l(n), l(n));
    let full = b.bin32(BinOp::LtU, l(slots), l(twice));
    b.if_(l(full), |b| {
        // Slots: a power of two, at least four times the rows and sixteen.
        let want = b.bin32(BinOp::Add, l(twice), l(twice));
        let cap = b.set(ValTy::I32, Expr::Op(i32c(16)));
        b.loop_(|b| {
            let enough = b.bin32(BinOp::GeU, l(cap), l(want));
            b.emit(Inst::BrIf(l(enough), 1));
            b.assign(cap, Expr::Bin(BinOp::Add, ValTy::I32, l(cap), l(cap)));
            b.emit(Inst::Br(0));
        });
        let bytes = b.bin32(BinOp::Mul, l(cap), i32c(4));
        let size = b.bin32(BinOp::Add, l(bytes), i32c(INDEX_SLOTS_AT as i32));
        let made = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        let mask = b.bin32(BinOp::Sub, l(cap), i32c(1));
        b.store(MemTy::I32, l(made), INDEX_MASK_AT, l(mask));
        let first = b.bin32(BinOp::Add, l(made), i32c(INDEX_SLOTS_AT as i32));
        b.emit(Inst::Zero {
            dst: l(first),
            len: l(bytes),
        });
        b.store(MemTy::I32, l(header), INDEX_AT, l(made));
        b.assign(index, Expr::Op(l(made)));
        b.assign(covered, Expr::Op(i32c(0)));
    });
    let mask = b.load(MemTy::I32, l(index), INDEX_MASK_AT);
    // Each row it does not hold yet, in the first empty slot from its key's.
    let i = b.set(ValTy::I32, Expr::Op(l(covered)));
    let before = b.bin32(BinOp::Mul, l(covered), l(stride));
    let row = b.bin32(BinOp::Add, l(rows), l(before));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let key = kind.read(b, row);
        let h = kind.hash(b, &key);
        let at = b.bin32(BinOp::And, l(h), l(mask));
        let addr = b.local(ValTy::I32);
        b.loop_(|b| {
            let off = b.bin32(BinOp::Mul, l(at), i32c(4));
            b.assign(addr, Expr::Bin(BinOp::Add, ValTy::I32, l(index), l(off)));
            let slot = b.load(MemTy::I32, l(addr), INDEX_SLOTS_AT);
            let free = b.un(UnOp::Eqz, ValTy::I32, l(slot));
            b.emit(Inst::BrIf(l(free), 1));
            let next = b.bin32(BinOp::Add, l(at), i32c(1));
            b.assign(at, Expr::Bin(BinOp::And, ValTy::I32, l(next), l(mask)));
            b.emit(Inst::Br(0));
        });
        let held = b.bin32(BinOp::Add, l(i), i32c(1));
        b.store(MemTy::I32, l(addr), INDEX_SLOTS_AT, l(held));
        b.assign(row, Expr::Bin(BinOp::Add, ValTy::I32, l(row), l(stride)));
        b.assign(i, Expr::Op(l(held)));
        b.emit(Inst::Br(0));
    });
    b.store(MemTy::I32, l(index), INDEX_COVERED_AT, l(n));
    b.ret(vec![l(index)]);
    b.finish()
}

/// `hash_text(ptr, len)`: FNV-1a over the string's bytes, eight at a time while
/// eight are left, then one at a time, spread as an int key's hash is.
fn hash_text() -> Function {
    let mut b = FnBuilder::new(HASH_TEXT, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
    let (ptr, len) = (b.param(0), b.param(1));
    let h = b.set(ValTy::I64, Expr::Op(i64c(FNV_START)));
    let at = b.set(ValTy::I32, Expr::Op(l(ptr)));
    let end = b.bin32(BinOp::Add, l(ptr), l(len));
    b.loop_(|b| {
        let left = b.bin32(BinOp::Sub, l(end), l(at));
        let short = b.bin32(BinOp::LtS, l(left), i32c(8));
        b.emit(Inst::BrIf(l(short), 1));
        let w = b.load(MemTy::I64, l(at), 0);
        let x = b.bin64(BinOp::Xor, l(h), l(w));
        b.assign(h, Expr::Bin(BinOp::Mul, ValTy::I64, l(x), i64c(FNV_PRIME)));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(8)));
        b.emit(Inst::Br(0));
    });
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(at), l(end));
        b.emit(Inst::BrIf(l(done), 1));
        let byte = b.load(MemTy::U8, l(at), 0);
        let wide = b.un(UnOp::ExtendU, ValTy::I32, l(byte));
        let x = b.bin64(BinOp::Xor, l(h), l(wide));
        b.assign(h, Expr::Bin(BinOp::Mul, ValTy::I64, l(x), i64c(FNV_PRIME)));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let out = spread(&mut b, h);
    b.ret(vec![l(out)]);
    b.finish()
}

fn room() -> Function {
    let mut b = FnBuilder::new(
        ROOM,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride, extra) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let want = b.bin32(BinOp::Add, l(n), l(extra));
    // Rows of this run's, not read by a loop, with room: changed where they are.
    let some = b.bin32(BinOp::Ne, l(rows), i32c(0));
    b.if_(l(some), |b| {
        let at = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
        let cap = b.load(MemTy::I32, l(at), CAP_AT);
        let read = b.load(MemTy::I32, l(at), READ_AT);
        let fits = b.bin32(BinOp::GeU, l(cap), l(want));
        let free = b.un(crate::UnOp::Eqz, ValTy::I32, l(read));
        let both = b.bin32(BinOp::And, l(fits), l(free));
        b.if_(l(both), |b| b.ret(vec![l(rows)]));
    });
    // New rows: room for twice as many, and at least four.
    let twice = b.bin32(BinOp::Mul, l(want), i32c(2));
    let cap = b.set(ValTy::I32, Expr::Op(l(twice)));
    let small = b.bin32(BinOp::LtS, l(cap), i32c(4));
    b.if_(l(small), |b| b.assign(cap, Expr::Op(i32c(4))));
    let bytes = b.bin32(BinOp::Mul, l(cap), l(stride));
    let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
    let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(base), CAP_AT, l(cap));
    b.store(MemTy::I32, l(base), READ_AT, i32c(0));
    // The new rows are the old ones moved: what was decoded, and what changed, stay
    // known; so does their index, whose row numbers are the same (the old rows are
    // never looked up again: the var names the new ones). Rows from nothing were
    // never decoded and have no index.
    // LOW_AT and TABLE_AT, then INDEX_AT and SCANNED_AT, eight bytes each.
    b.store(MemTy::I64, l(base), LOW_AT, i64c(0));
    b.store(MemTy::I64, l(base), INDEX_AT, i64c(0));
    b.if_(l(some), |b| {
        let old = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
        let kept = b.load(MemTy::I64, l(old), LOW_AT);
        let index = b.load(MemTy::I64, l(old), INDEX_AT);
        b.store(MemTy::I64, l(base), LOW_AT, l(kept));
        b.store(MemTy::I64, l(base), INDEX_AT, l(index));
        b.store(MemTy::I32, l(old), INDEX_AT, i32c(0));
    });
    let new = b.bin32(BinOp::Add, l(base), i32c(HEADER));
    let used = b.bin32(BinOp::Mul, l(n), l(stride));
    b.emit(Inst::Copy {
        dst: l(new),
        src: l(rows),
        len: l(used),
    });
    b.ret(vec![l(new)]);
    b.finish()
}

fn cut() -> Function {
    let mut b = FnBuilder::new(
        CUT,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride, at) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let own = b.call_fn(ROOM, vec![l(rows), l(n), l(stride), i32c(0)], &[ValTy::I32])[0];
    // From row `at` on, the rows are not the ones decoded.
    changed_from(&mut b, own, at);
    // The rows after it, one place down (`memory.copy` moves overlapping bytes):
    // their numbers change, so the index goes (the next lookups look through, and
    // make a new one by the same rule).
    let header = b.bin32(BinOp::Sub, l(own), i32c(HEADER));
    b.store(MemTy::I64, l(header), INDEX_AT, i64c(0));
    let before = b.bin32(BinOp::Mul, l(at), l(stride));
    let to = b.bin32(BinOp::Add, l(own), l(before));
    let from = b.bin32(BinOp::Add, l(to), l(stride));
    let after = b.bin32(BinOp::Sub, l(n), l(at));
    let after = b.bin32(BinOp::Sub, l(after), i32c(1));
    let len = b.bin32(BinOp::Mul, l(after), l(stride));
    b.emit(Inst::Copy {
        dst: l(to),
        src: l(from),
        len: l(len),
    });
    b.ret(vec![l(own)]);
    b.finish()
}

/// Note that `rows`' row `at` and those after it are not as they were decoded
/// ([`LOW_AT`]).
pub fn changed_from(b: &mut FnBuilder, rows: crate::Local, at: crate::Local) {
    let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
    let low = b.load(MemTy::I32, l(header), LOW_AT);
    let lower = b.bin32(BinOp::LtU, l(at), l(low));
    b.if_(l(lower), |b| b.store(MemTy::I32, l(header), LOW_AT, l(at)));
}

fn column() -> Function {
    let mut b = FnBuilder::new(COLUMN, vec![ValTy::I32; 6], vec![ValTy::I32]);
    let (rows, n, stride, offset, width, out) = (
        b.param(0),
        b.param(1),
        b.param(2),
        b.param(3),
        b.param(4),
        b.param(5),
    );
    let size = b.bin32(BinOp::Mul, l(n), l(out));
    let new = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let from = b.bin32(BinOp::Add, l(rows), l(offset));
    let to = b.set(ValTy::I32, Expr::Op(l(new)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        b.emit(Inst::Copy {
            dst: l(to),
            src: l(from),
            len: l(width),
        });
        b.assign(from, Expr::Bin(BinOp::Add, ValTy::I32, l(from), l(stride)));
        b.assign(to, Expr::Bin(BinOp::Add, ValTy::I32, l(to), l(out)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(new)]);
    b.finish()
}

/// `patina.frames.share(table)` ([`crate::SHARE_FRAMES`]) for frames laid out as
/// `layouts`, in the table's order: each map a var holds marked as read
/// ([`READ_AT`]). A frame the run did not open is 0 in the table, and passed over.
pub fn share_frames(layouts: &[FrameLayout]) -> Function {
    let mut b = FnBuilder::new(crate::SHARE_FRAMES, vec![ValTy::I32], vec![]);
    let table = b.param(0);
    for (c, layout) in layouts.iter().enumerate() {
        let maps: Vec<u32> = layout.slots[..layout.vars]
            .iter()
            .filter(|s| matches!(s.ty, Ty::Map(_)))
            .map(|s| s.offset)
            .collect();
        if maps.is_empty() {
            continue;
        }
        let frame = b.load(MemTy::I32, l(table), crate::lower::ctx_offset(c as u16));
        b.if_(l(frame), |b| {
            for at in maps {
                let rows = b.load(MemTy::I32, l(frame), at);
                b.if_(l(rows), |b| {
                    let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
                    b.store(MemTy::I32, l(header), READ_AT, i32c(1));
                });
            }
        });
    }
    b.ret(vec![]);
    b.finish()
}
