//! Requests [A7]: what a player's client code or screen asks of a component. The
//! engine delivers each as host event `Request`, a record of who sent it (their
//! connection and durable id), the entity it is about, the component, the request's
//! name and its values' bytes, and whether a screen sent it. The engine does not
//! look at the values: this module decodes them itself, from client code's postcard
//! in the handler's order or from a screen's `BindingValue`s, and runs the
//! component's handler on that entity, the sender first. A request whose values
//! are not exactly the handler's (a wrong kind, too few, bytes left over) is
//! dropped: it is marked handled, and the handler never sees it. A string a
//! request carries must be UTF-8 [N08]: the engine passes on the client's bytes
//! unread, and the canonical ABI traps on a string that isn't once it reaches the
//! host (a `print`, a part, a host call). A request that carries one is refused
//! before its handler runs, and the mod's log says so.

use patina_host::schema::{Field, Prim, Ty as STy};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::task_rt;
use patina_ir::{
    BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy, runtime, strings,
};
use patina_sema::items::Const;
use patina_sema::{HandlerSig, Ty};

use crate::glue::{Frame, Glue};
use patina_link::codec::{Skips, read_varint, read_varint32};

/// A request handler of a component [A7].
pub struct RequestDispatch<'a> {
    pub component: usize,
    pub handler: &'a HandlerSig,
    pub label: u32,
    /// The components a run of it reaches.
    pub reach: Vec<usize>,
    /// For each value after the sender, how many cases its enum has (0 for any
    /// other value).
    pub cases: Vec<u32>,
}

impl RequestDispatch<'_> {
    pub fn name(&self) -> &str {
        self.handler.request.as_deref().unwrap_or_default()
    }
}

/// The most bytes a string a request carries may take.
pub const STRING_BYTES: u32 = 256;

/// `patina.client.request.<Component>.<name>(values…, handle, id)`: client code's
/// request, its values encoded as [`values_fn`] decodes client code's bytes, sent
/// with `requests.send` about the entity by this machine's handle [A7, P6;
/// items-screens-1].
pub const SEND: &str = "patina.client.request.";

/// `patina.request.<Component>.<name>(bundle, target, target_id, peer, high, low,
/// values, len, from_screen)`.
pub fn request_name(frame: &Frame<'_>, name: &str) -> String {
    format!("patina.request.{}.{name}", frame.component.name)
}

/// The most bytes a request's values take, in either form: what the engine lets
/// one request carry (`RequestDecl.max_bytes`).
pub fn max_bytes(h: &HandlerSig) -> u32 {
    let (mut client, mut screen) = (0u32, 5u32);
    for p in h.params.iter().skip(1) {
        // An optional's tag byte, from client code.
        let (inner, tag) = match p.ty {
            Ty::Opt(t) => (*t, 1),
            t => (t, 0),
        };
        let (c, s) = match inner {
            Ty::Int => (10, 6),
            Ty::Float => (8, 5),
            Ty::Bool => (1, 2),
            // A place or a thing: client code's alone, as three numbers or an id
            // [D1]. A screen sends none.
            t if place(t) => (3 * 10, 0),
            t if t.is_carrier() => (5, 0),
            // A record is sent as its full id.
            Ty::Str | Ty::Struct(_) => (5 + STRING_BYTES, 6 + STRING_BYTES),
            _ => (5, 6),
        };
        client += c + tag;
        screen += s;
    }
    client.max(screen)
}

/// The screen's `BindingValue` cases a request reads.
const SCREEN_U16: i32 = 0;
const SCREEN_U32: i32 = 1;
const SCREEN_F32: i32 = 2;
const SCREEN_BOOL: i32 = 3;
const SCREEN_STR: i32 = 4;

fn and(b: &mut FnBuilder, ok: Local, cond: Local) {
    b.assign(ok, Expr::Bin(BinOp::And, ValTy::I32, l(ok), l(cond)));
}

/// `values(at, n, screen, kinds, count, out) -> ok`: a request's values, decoded
/// and checked by one function for every request of the mod. `kinds` is the
/// handler's table: a `u32` a value, its kind ([`INT`], [`FLOAT`], [`BOOL`],
/// [`STR`], [`CASE`]), [`OPTIONAL`] and [`DEFAULTED`] when it is so, and, for a
/// case, how many cases its enum has above it. Each value goes to sixteen bytes of
/// `out`: a number or a case at the start, a string's address there and its length
/// eight bytes on, and at twelve [`GIVEN`] when it was sent and [`SOME`] when it
/// is an optional's value. Client code sends an optional as a tag byte and then
/// the value when there is one; a screen sends only values there are. A value with
/// a default may be left out, with every one after it: client code's bytes end
/// there, a screen's list does. Not ok when the bytes are not exactly those values,
/// in either form [rung 13]. In a mod whose requests carry a `string` ([`text`]),
/// [`NOT_UTF8`] when they are exactly those values but a string's bytes (or a
/// record id's) are not UTF-8 [N08].
pub const VALUES: &str = "patina.request.values";

/// [`VALUES`]' answer for a request whose values are its handler's but one of whose
/// strings is not UTF-8 [N08]. Ok is 1, not ok 0.
pub const NOT_UTF8: i32 = 2;

/// The words in a mod's log for a request refused by [`NOT_UTF8`] [N08].
pub fn not_utf8_words(component: &str, request: &str) -> String {
    format!(
        "A `{request}` request to `{component}` was refused: a string in it is not UTF-8 \
         (the client is broken or altered)."
    )
}

/// The words in a mod's log for a request dropped because its values are not its
/// handler's (a wrong kind, too few, too many, a record not found), at the handler,
/// which names the request: one text for every request of the mod
/// [items-screens-1, dec:451-457].
pub const DROPPED_WORDS: &str = "A request to this handler was dropped: its values are not the \
     handler's (the client is out of date, broken or altered).";

/// A value's kind in a handler's table.
pub const INT: u32 = 0;
pub const FLOAT: u32 = 1;
pub const BOOL: u32 = 2;
pub const STR: u32 = 3;
pub const CASE: u32 = 4;
/// A part of a `Vec3`: its eight bytes, a finite number [D1].
pub const POINT: u32 = 5;
/// A part of a `BlockPos`: zigzag LEB128, inside an `i32` [D1].
pub const CELL: u32 = 6;
/// An entity: LEB128, the `u32` id its sender's client knows it by [D1].
pub const THING: u32 = 7;
/// The value is an optional [rung 13].
pub const OPTIONAL: u32 = 0x10;
/// The value may be left out [rung 13].
pub const DEFAULTED: u32 = 0x20;
/// In a value's flags: it was sent, and an optional's is there.
pub const GIVEN: u32 = 1;
pub const SOME: u32 = 2;

/// A handler's table for [`VALUES`]: a `u32` a value.
pub fn kinds(r: &RequestDispatch<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    for (p, cases) in r.handler.params.iter().skip(1).zip(&r.cases) {
        let (inner, optional) = match p.ty {
            Ty::Opt(t) => (*t, OPTIONAL),
            t => (t, 0),
        };
        let kind = match inner {
            Ty::Int => INT,
            Ty::Float => FLOAT,
            Ty::Bool => BOOL,
            // A record: its full id.
            Ty::Str | Ty::Struct(_) => STR,
            t if t.is_carrier() => THING,
            Ty::Host(h) if h.repr.is_layout("point") => POINT,
            Ty::Host(h) if h.repr.is_layout("blockpos") => CELL,
            _ => CASE | (cases << 8),
        };
        let defaulted = if p.default.is_some() { DEFAULTED } else { 0 };
        for _ in 0..slots(inner) {
            out.extend_from_slice(&(kind | optional | defaulted).to_le_bytes());
        }
    }
    out
}

/// A `Vec3` or a `BlockPos` [D1].
fn place(ty: Ty) -> bool {
    matches!(ty, Ty::Host(h) if h.repr.is_layout("point") || h.repr.is_layout("blockpos"))
}

/// How many of [`VALUES`]' slots a request value takes: a place's three numbers
/// one each [D1], any other value one.
pub fn slots(ty: Ty) -> usize {
    if place(ty) { 3 } else { 1 }
}

/// Whether a mod's requests need [`values_fn`]'s places: one carries a `Vec3`, a
/// `BlockPos` or an `Entity` [D1]. Every other mod's is as it was before, byte for
/// byte.
pub fn places(requests: &[RequestDispatch<'_>]) -> bool {
    requests.iter().any(|r| {
        r.handler
            .params
            .iter()
            .skip(1)
            .any(|p| place(p.ty) || p.ty.is_carrier())
    })
}

/// [`VALUES`]. `full` when a request of the mod carries an optional, a default or
/// a record ([`full`]): every other mod's is as it was before rung 13, byte for byte.
/// `text` when one carries a `string` ([`text`]): each string that fits is checked
/// for UTF-8 ([`strings::UTF8`]), and the answer may be [`NOT_UTF8`]; every other
/// mod's is as it was before N08. `places` when one carries a place or a thing
/// ([`places`]): its parts are read ([`POINT`], [`CELL`], [`THING`]), and a screen,
/// which sends none, never fits one.
pub fn values_fn(full: bool, text: bool, places: bool) -> Function {
    let mut b = FnBuilder::new(VALUES, vec![ValTy::I32; 6], vec![ValTy::I32]);
    let (at, n, screen, kinds, count, out) = (
        b.param(0),
        b.param(1),
        b.param(2),
        b.param(3),
        b.param(4),
        b.param(5),
    );
    let p = b.set(ValTy::I32, Expr::Op(l(at)));
    let end = b.bin32(BinOp::Add, l(at), l(n));
    let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
    // Whether every string read so far is UTF-8 [N08].
    let utf8 = text.then(|| b.set(ValTy::I32, Expr::Op(i32c(1))));
    // A screen's: a list as long as the handler's values, or, when some may be
    // left out, no longer.
    let sent = if full {
        Some(b.set(ValTy::I32, Expr::Op(i32c(0))))
    } else {
        None
    };
    b.if_(l(screen), |b| {
        let c = read_varint32(b, p);
        let fits = match sent {
            Some(s) => {
                b.assign(s, Expr::Op(l(c)));
                b.bin32(BinOp::GeU, l(count), l(c))
            }
            None => b.bin32(BinOp::Eq, l(c), l(count)),
        };
        and(b, ok, fits);
    });
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let slot = b.set(ValTy::I32, Expr::Op(l(out)));
    let table = b.set(ValTy::I32, Expr::Op(l(kinds)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(count));
        b.emit(Inst::BrIf(l(done), 1));
        let word = b.load(MemTy::I32, l(table), 0);
        let kind = b.bin32(BinOp::And, l(word), i32c(if full { 0x0f } else { 0xff }));
        let cases = b.bin32(BinOp::ShrU, l(word), i32c(8));
        let is = |b: &mut FnBuilder, k: u32| b.bin32(BinOp::Eq, l(kind), i32c(k as i32));
        let read = |b: &mut FnBuilder| {
            // A screen sends each value with its kind: the one the handler wants, or,
            // for an `int`, an `F32` that is whole. A screen's number written in its
            // document (`Literal(3)`) and a script's number it shows are `F32`s
            // [A2: rung 10].
            let int_as_float = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.if_(l(screen), |b| {
                let tag = read_varint32(b, p);
                let tag_is = |b: &mut FnBuilder, t: i32| b.bin32(BinOp::Eq, l(tag), i32c(t));
                let whole = {
                    let a = tag_is(b, SCREEN_U16);
                    let c = tag_is(b, SCREEN_U32);
                    b.bin32(BinOp::Or, l(a), l(c))
                };
                let float = tag_is(b, SCREEN_F32);
                let boolean = tag_is(b, SCREEN_BOOL);
                let string = tag_is(b, SCREEN_STR);
                let fits = b.set(ValTy::I32, Expr::Op(l(whole)));
                let k_float = is(b, FLOAT);
                b.if_(l(k_float), |b| b.assign(fits, Expr::Op(l(float))));
                let k_bool = is(b, BOOL);
                b.if_(l(k_bool), |b| b.assign(fits, Expr::Op(l(boolean))));
                let k_str = is(b, STR);
                b.if_(l(k_str), |b| b.assign(fits, Expr::Op(l(string))));
                let k_int = is(b, INT);
                let as_float = b.bin32(BinOp::And, l(k_int), l(float));
                b.assign(int_as_float, Expr::Op(l(as_float)));
                b.assign(fits, Expr::Bin(BinOp::Or, ValTy::I32, l(fits), l(as_float)));
                if places {
                    let sent_none = b.bin32(BinOp::GeU, l(kind), i32c(POINT as i32));
                    b.if_(l(sent_none), |b| b.assign(fits, Expr::Op(i32c(0))));
                }
                and(b, ok, fits);
            });
            let k_int = is(b, INT);
            let k_float = is(b, FLOAT);
            let k_bool = is(b, BOOL);
            let k_str = is(b, STR);
            let k_case = is(b, CASE);
            b.if_(l(k_int), |b| {
                b.if_else(
                    l(int_as_float),
                    |b| {
                        // A screen's `F32`: whole and inside an `int`. Back from an `int`
                        // it is the same number (NaN, an infinity and what saturates are
                        // not), and 2^63, which saturates to the largest, is above it.
                        let bits = b.load(MemTy::I32, l(p), 0);
                        let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
                        let n = b.un(UnOp::F64ToI64, ValTy::F64, l(v));
                        let back = b.un(UnOp::I64ToF64, ValTy::I64, l(n));
                        let same =
                            b.set(ValTy::I32, Expr::Bin(BinOp::Eq, ValTy::F64, l(back), l(v)));
                        and(b, ok, same);
                        let top = Operand::F64(9_223_372_036_854_775_808f64.to_bits());
                        let below = b.set(ValTy::I32, Expr::Bin(BinOp::LtS, ValTy::F64, l(v), top));
                        and(b, ok, below);
                        b.store(MemTy::I64, l(slot), 0, l(n));
                    },
                    |b| {
                        let u = read_varint(b, p);
                        // Client code's are zigzag; a screen's `U16` and `U32` are not.
                        b.if_else(
                            l(screen),
                            |b| b.store(MemTy::I64, l(slot), 0, l(u)),
                            |b| {
                                let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                                let low = b.bin64(BinOp::And, l(u), i64c(1));
                                let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
                                let v = b.bin64(BinOp::Xor, l(half), l(neg));
                                b.store(MemTy::I64, l(slot), 0, l(v));
                            },
                        );
                    },
                );
            });
            b.if_(l(k_float), |b| {
                b.if_else(
                    l(screen),
                    |b| {
                        let bits = b.load(MemTy::I32, l(p), 0);
                        let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
                        b.store(MemTy::F64, l(slot), 0, l(v));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
                    },
                    |b| {
                        let v = b.load(MemTy::F64, l(p), 0);
                        b.store(MemTy::F64, l(slot), 0, l(v));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)));
                    },
                );
            });
            b.if_(l(k_bool), |b| {
                let v = b.load(MemTy::U8, l(p), 0);
                let bit = b.bin32(BinOp::GeU, i32c(1), l(v));
                and(b, ok, bit);
                b.store(MemTy::I32, l(slot), 0, l(v));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
            });
            b.if_(l(k_str), |b| {
                let n = read_varint32(b, p);
                let room = b.bin32(BinOp::Sub, l(end), l(p));
                let fits = b.bin32(BinOp::GeU, l(room), l(n));
                and(b, ok, fits);
                b.store(MemTy::I32, l(slot), 0, l(p));
                b.store(MemTy::I32, l(slot), 8, l(n));
                if let Some(utf8) = utf8 {
                    b.if_(l(fits), |b| {
                        let valid = b.call_fn(strings::UTF8, vec![l(p), l(n)], &[ValTy::I32])[0];
                        and(b, utf8, valid);
                    });
                }
                b.if_else(
                    l(fits),
                    |b| b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n))),
                    |b| b.assign(p, Expr::Op(l(end))),
                );
            });
            b.if_(l(k_case), |b| {
                let u = read_varint(b, p);
                let v = b.un(UnOp::Wrap, ValTy::I64, l(u));
                let case = b.bin32(BinOp::LtU, l(v), l(cases));
                and(b, ok, case);
                b.store(MemTy::I32, l(slot), 0, l(v));
            });
            if places {
                read_places(b, kind, p, slot, ok);
            }
        };
        match sent {
            None => read(b),
            Some(sent) => {
                let optional = b.bin32(BinOp::And, l(word), i32c(OPTIONAL as i32));
                let optional = b.bin32(BinOp::Ne, l(optional), i32c(0));
                let defaulted = b.bin32(BinOp::And, l(word), i32c(DEFAULTED as i32));
                b.store(MemTy::I32, l(slot), 12, i32c(0));
                // Sent: in a screen's list, or before client code's bytes end.
                let listed = b.bin32(BinOp::LtS, l(i), l(sent));
                let left = b.bin32(BinOp::LtU, l(p), l(end));
                let more = b.set(ValTy::I32, Expr::Op(l(left)));
                b.if_(l(screen), |b| b.assign(more, Expr::Op(l(listed))));
                b.if_else(
                    l(more),
                    |b| {
                        let tagged = b.un(UnOp::Eqz, ValTy::I32, l(screen));
                        let tagged = b.bin32(BinOp::And, l(tagged), l(optional));
                        b.if_else(
                            l(tagged),
                            |b| {
                                // Client code's optional: 0 none, 1 and the value.
                                let tag = b.load(MemTy::U8, l(p), 0);
                                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                                let bit = b.bin32(BinOp::GeU, i32c(1), l(tag));
                                and(b, ok, bit);
                                b.if_else(
                                    l(tag),
                                    |b| {
                                        read(b);
                                        b.store(
                                            MemTy::I32,
                                            l(slot),
                                            12,
                                            i32c((GIVEN | SOME) as i32),
                                        );
                                    },
                                    |b| b.store(MemTy::I32, l(slot), 12, i32c(GIVEN as i32)),
                                );
                            },
                            |b| {
                                read(b);
                                let some = b.bin32(BinOp::Mul, l(optional), i32c(SOME as i32));
                                let flags = b.bin32(BinOp::Or, l(some), i32c(GIVEN as i32));
                                b.store(MemTy::I32, l(slot), 12, l(flags));
                            },
                        );
                    },
                    // Left out: only a value with a default may be.
                    |b| {
                        let may = b.bin32(BinOp::Ne, l(defaulted), i32c(0));
                        and(b, ok, may);
                    },
                );
            }
        }
        let within = b.bin32(BinOp::GeU, l(end), l(p));
        and(b, ok, within);
        b.assign(slot, Expr::Bin(BinOp::Add, ValTy::I32, l(slot), i32c(16)));
        b.assign(table, Expr::Bin(BinOp::Add, ValTy::I32, l(table), i32c(4)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let all = b.bin32(BinOp::Eq, l(p), l(end));
    and(&mut b, ok, all);
    match utf8 {
        // Exactly the values with a string that isn't UTF-8: 1 + 1.
        Some(utf8) => {
            let bad = b.un(UnOp::Eqz, ValTy::I32, l(utf8));
            let refused = b.bin32(BinOp::And, l(ok), l(bad));
            let answer = b.bin32(BinOp::Add, l(ok), l(refused));
            b.ret(vec![l(answer)]);
        }
        None => b.ret(vec![l(ok)]),
    }
    b.finish()
}

/// [`values_fn`]'s reads of a place's parts and a thing's id [D1], from client
/// code's bytes at `p` into the slot. A screen's never reach here: it fits none.
fn read_places(b: &mut FnBuilder, kind: Local, p: Local, slot: Local, ok: Local) {
    let is = |b: &mut FnBuilder, k: u32| b.bin32(BinOp::Eq, l(kind), i32c(k as i32));
    let k_point = is(b, POINT);
    b.if_(l(k_point), |b| {
        // A finite number: NaN and the infinities less themselves are not zero.
        let v = b.load(MemTy::F64, l(p), 0);
        let less = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(v), l(v)));
        let finite = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::F64, l(less), Operand::F64(0f64.to_bits())),
        );
        and(b, ok, finite);
        b.store(MemTy::F64, l(slot), 0, l(v));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)));
    });
    let k_cell = is(b, CELL);
    b.if_(l(k_cell), |b| {
        let u = read_varint(b, p);
        let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
        let low = b.bin64(BinOp::And, l(u), i64c(1));
        let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
        let v = b.bin64(BinOp::Xor, l(half), l(neg));
        // Inside an `i32`: the same number back from its low half.
        let w = b.un(UnOp::Wrap, ValTy::I64, l(v));
        let back = b.un(UnOp::ExtendS, ValTy::I32, l(w));
        let fits = b.set(ValTy::I32, Expr::Bin(BinOp::Eq, ValTy::I64, l(back), l(v)));
        and(b, ok, fits);
        b.store(MemTy::I64, l(slot), 0, l(v));
    });
    let k_thing = is(b, THING);
    b.if_(l(k_thing), |b| {
        let u = read_varint(b, p);
        let high = b.bin64(BinOp::ShrU, l(u), i64c(32));
        let fits = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, l(high), i64c(0)),
        );
        and(b, ok, fits);
        b.store(MemTy::I64, l(slot), 0, l(u));
    });
}

/// Whether a mod's requests need [`values_fn`]'s UTF-8 check: one carries a
/// `string` [N08]. (A record's id is sent as a string too, but one that isn't
/// UTF-8 names no record and is dropped before it reaches anything.)
pub fn text(requests: &[RequestDispatch<'_>]) -> bool {
    requests
        .iter()
        .any(|r| r.handler.params.iter().skip(1).any(|p| carries_text(p.ty)))
}

/// A `string` or a `string?`.
fn carries_text(ty: Ty) -> bool {
    ty == Ty::Str || ty.inner() == Some(Ty::Str)
}

/// Whether a mod's requests need [`values_fn`]'s fuller form: one carries an
/// optional, a default or a record [rung 13].
pub fn full(requests: &[RequestDispatch<'_>]) -> bool {
    requests.iter().any(|r| {
        r.handler
            .params
            .iter()
            .skip(1)
            .any(|p| p.default.is_some() || matches!(p.ty, Ty::Opt(_) | Ty::Struct(_)))
    })
}

/// A plain value a request carries, from its sixteen bytes at `out + at`, in
/// locals a default may replace: a number or a case, or a string's two.
fn plain_value(b: &mut FnBuilder, ty: Ty, out: Local, at: u32) -> Vec<Local> {
    match ty {
        Ty::Int => vec![b.load(MemTy::I64, l(out), at)],
        Ty::Float => vec![b.load(MemTy::F64, l(out), at)],
        Ty::Str => vec![
            b.load(MemTy::I32, l(out), at),
            b.load(MemTy::I32, l(out), at + 8),
        ],
        _ => vec![b.load(MemTy::I32, l(out), at)],
    }
}

/// A request value's default as the values it is [rung 13].
fn const_value(m: &mut Module, c: &Const) -> Vec<Operand> {
    match c {
        Const::Int(n) => vec![Operand::I64(*n)],
        Const::Float(bits) => vec![Operand::F64(*bits)],
        Const::Bool(v) => vec![i32c(i32::from(*v))],
        Const::Str(s) => {
            let d = m.data(s.as_bytes().to_vec());
            vec![Operand::Data(d), i32c(s.len() as i32)]
        }
        Const::Enum(_, case) => vec![i32c(i32::from(*case))],
        _ => vec![],
    }
}

/// Eight bytes at `p` as a big-endian `u64` (a durable id's half), advancing it.
pub(crate) fn read_be64(b: &mut FnBuilder, p: Local) -> Local {
    let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
    for i in 0..8 {
        let byte = b.load(MemTy::U8, l(p), i);
        let wide = b.un(UnOp::ExtendU, ValTy::I32, l(byte));
        let up = b.bin64(BinOp::Shl, l(v), i64c(8));
        b.assign(v, Expr::Bin(BinOp::Or, ValTy::I64, l(up), l(wide)));
    }
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)));
    v
}

impl Glue<'_> {
    /// [`request_name`]: one request of one component. The entity must carry what
    /// a run reaches and the sender what the handler's `with` says; the values
    /// must decode exactly; then the handler runs in its own nested run over the
    /// entity's frames, and what it changed is written back. `text` as for
    /// [`values_fn`]: a request refused for a string that isn't UTF-8 says so in the
    /// mod's log, at the handler [N08].
    pub fn request_fn(
        &self,
        m: &mut Module,
        r: &RequestDispatch<'_>,
        frames: &[Frame<'_>],
        text: bool,
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        let mut b = FnBuilder::new(
            request_name(&frames[r.component], r.name()),
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![],
        );
        let (bundle, target, target_id) = (b.param(0), b.param(1), b.param(2));
        let (peer, high, low) = (b.param(3), b.param(4), b.param(5));
        let (at, n, screen) = (b.param(6), b.param(7), b.param(8));
        for &c in &r.reach {
            let present = self.carries(&mut b, frames, c, l(bundle), l(target));
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| b.ret(vec![]));
        }
        // The sender, as they are now: their body, which `with` asks of.
        let found = b.call_fn(
            task_rt::PLAYER_AGAIN,
            vec![l(high), l(low)],
            &[ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let (body, body_id) = (found[1], found[2]);
        let with = r
            .handler
            .params
            .first()
            .map(|p| p.with.clone())
            .unwrap_or_default();
        let fits = self.has_components(&mut b, frames, &with, l(bundle), body);
        let not = b.un(UnOp::Eqz, ValTy::I32, l(fits));
        b.if_(l(not), |b| b.ret(vec![]));
        // The values, in either form; a request that is not exactly them is
        // dropped.
        let tys: Vec<Ty> = r.handler.params.iter().skip(1).map(|p| p.ty).collect();
        let table = m.data(kinds(r));
        // A slot a value, but a place's three numbers take one each [D1].
        let count: usize = tys.iter().map(|t| slots(*t)).sum();
        let size = 16 * count as i32;
        let out = b.call_fn(
            runtime::ALLOC,
            vec![i32c(size.max(8)), i32c(8)],
            &[ValTy::I32],
        )[0];
        let ok = b.call_fn(
            VALUES,
            vec![
                l(at),
                l(n),
                l(screen),
                Operand::Data(table),
                i32c(count as i32),
                l(out),
            ],
            &[ValTy::I32],
        )[0];
        // A request with a string among its values may be refused for its bytes
        // [N08]: in words, at the handler.
        let words = match text && kinds(r).chunks(4).any(|k| k[0] & 0x0f == STR as u8) {
            true => Some(self.refused_words(m, r, &b)?),
            false => None,
        };
        // A request whose values are not the handler's is dropped, and the mod's
        // log says so at the handler [items-screens-1, dec:451-457].
        let (dropped_log, dropped) = self.warn_at_handler(m, r, &b, DROPPED_WORDS.to_string())?;
        let (dropped_log, dropped) = (&dropped_log, &dropped);
        let drop_here = move |b: &mut FnBuilder| {
            b.emit(Inst::Call {
                callee: dropped_log.clone(),
                args: dropped.clone(),
                results: vec![],
            });
            b.ret(vec![]);
        };
        match words {
            Some((log, args)) => {
                let good = b.bin32(BinOp::Eq, l(ok), i32c(1));
                let bad = b.un(UnOp::Eqz, ValTy::I32, l(good));
                b.if_(l(bad), |b| {
                    let refused = b.bin32(BinOp::Eq, l(ok), i32c(NOT_UTF8));
                    b.if_(l(refused), |b| {
                        b.emit(Inst::Call {
                            callee: log,
                            args,
                            results: vec![],
                        });
                        b.ret(vec![]);
                    });
                    drop_here(b);
                });
            }
            None => {
                let bad = b.un(UnOp::Eqz, ValTy::I32, l(ok));
                b.if_(l(bad), drop_here);
            }
        }
        // Each value from its sixteen bytes.
        let mut outs: Vec<Local> = Vec::new();
        let params: Vec<&patina_sema::items::HandlerParam> =
            r.handler.params.iter().skip(1).collect();
        let mut k = 0usize;
        for (ty, p) in tys.iter().zip(params) {
            let at = 16 * k as u32;
            k += slots(*ty);
            match ty {
                // A place: its three numbers, a slot each [D1].
                t if place(*t) => {
                    let mem = match patina_ir::lower::flat(*t)[0] {
                        ValTy::F64 => MemTy::F64,
                        _ => MemTy::I64,
                    };
                    for c in 0..3 {
                        outs.push(b.load(mem, l(out), at + 16 * c));
                    }
                }
                // A thing: found again by the id the sender's client knows it by,
                // in that client's view. One that left it, or is gone, is a race
                // and not a broken client: the request is let go without a word
                // [D1].
                t if t.is_carrier() => {
                    let id = b.load(MemTy::I64, l(out), at);
                    let id = b.un(UnOp::Wrap, ValTy::I64, l(id));
                    let (found, handle, durable) = self.thing_of(m, &mut b, peer, high, low, id)?;
                    let missing = b.un(UnOp::Eqz, ValTy::I32, l(found));
                    b.if_(l(missing), |b| b.ret(vec![]));
                    if !p.with.is_empty() {
                        let fits = self.has_components(&mut b, frames, &p.with, l(bundle), handle);
                        let not = b.un(UnOp::Eqz, ValTy::I32, l(fits));
                        b.if_(l(not), |b| b.ret(vec![]));
                    }
                    outs.push(handle);
                    outs.push(durable);
                }
                // A record: found by the id sent, or the request is dropped
                // [rung 13, spec 1.11].
                Ty::Struct(s) => {
                    let ptr = b.load(MemTy::I32, l(out), at);
                    let len = b.load(MemTy::I32, l(out), at + 8);
                    let found = b.call_fn(
                        &format!("{}{}", crate::world::DATA_FIND, s.name),
                        vec![l(ptr), l(len)],
                        &[ValTy::I32; 2],
                    );
                    let missing = b.un(UnOp::Eqz, ValTy::I32, l(found[0]));
                    b.if_(l(missing), drop_here);
                    for (c, vt) in patina_ir::lower::flat(*ty).into_iter().enumerate() {
                        let mem = match vt {
                            ValTy::I32 => MemTy::I32,
                            ValTy::I64 => MemTy::I64,
                            _ => MemTy::F64,
                        };
                        outs.push(b.load(mem, l(found[1]), 8 * c as u32));
                    }
                }
                Ty::Opt(inner) => {
                    let inner: Ty = **inner;
                    let v = plain_value(&mut b, inner, out, at);
                    let flags = b.load(MemTy::I32, l(out), at + 12);
                    let some = b.bin32(BinOp::And, l(flags), i32c(SOME as i32));
                    let some = b.bin32(BinOp::Ne, l(some), i32c(0));
                    // Left out with a value as its default: that value.
                    if let Some(d) = p.default.as_ref().filter(|d| **d != Const::None) {
                        let given = b.bin32(BinOp::And, l(flags), i32c(GIVEN as i32));
                        let left = b.un(UnOp::Eqz, ValTy::I32, l(given));
                        let dv = const_value(m, d);
                        b.if_(l(left), |b| {
                            b.assign(some, Expr::Op(i32c(1)));
                            for (x, y) in v.iter().zip(&dv) {
                                b.assign(*x, Expr::Op(y.clone()));
                            }
                        });
                    }
                    if inner.has_niche() {
                        // An enum: its case, or -1 for none.
                        let none = patina_ir::lower::none_of(*ty);
                        for (x, n) in v.iter().zip(none) {
                            let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                            b.if_(l(none), |b| b.assign(*x, Expr::Op(n)));
                            outs.push(*x);
                        }
                    } else {
                        outs.push(some);
                        outs.extend(v);
                    }
                }
                _ => {
                    let v = plain_value(&mut b, *ty, out, at);
                    if let Some(d) = &p.default {
                        let flags = b.load(MemTy::I32, l(out), at + 12);
                        let given = b.bin32(BinOp::And, l(flags), i32c(GIVEN as i32));
                        let left = b.un(UnOp::Eqz, ValTy::I32, l(given));
                        let dv = const_value(m, d);
                        b.if_(l(left), |b| {
                            for (x, y) in v.iter().zip(&dv) {
                                b.assign(*x, Expr::Op(y.clone()));
                            }
                        });
                    }
                    outs.extend(v);
                }
            }
        }
        b.call(begin, vec![], &[ValTy::I32]);
        b.emit(Inst::Call {
            callee: enter,
            args: vec![i32c(r.label as i32), i64c(0)],
            results: vec![],
        });
        let ctx = self.open_frames(&mut b, frames, &r.reach, l(bundle), l(target));
        let mut args = vec![
            l(ctx),
            l(target),
            l(target_id),
            l(peer),
            l(high),
            l(low),
            l(body),
            l(body_id),
        ];
        args.extend(outs.iter().map(|x| l(*x)));
        // A run its sender caused: its edits act as them [B6].
        let acting = self.set_run_player(m, &mut b, i32c(1), [l(peer), l(high), l(low)]);
        b.call_fn(&r.handler.qualified, args, &[]);
        self.restore_run_player(m, &mut b, acting);
        Self::flush_frames(&mut b, ctx);
        b.emit(Inst::Call {
            callee: leave,
            args: vec![i64c(0)],
            results: vec![],
        });
        b.call(commit, vec![], &[ValTy::I32]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// The entity `player` (`peer`, `high`, `low`)'s client knows by `id`
    /// (`client-ids.resolve-id`) [D1]: whether there is one, its handle and its
    /// durable id. None when it left that client's view or is gone, and when the
    /// host refuses.
    fn thing_of(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        peer: Local,
        high: Local,
        low: Local,
        id: Local,
    ) -> Result<(Local, Local, Local), String> {
        let iface = format!("manifold:entity/client-ids@{}", self.resolved.version);
        let (resolve, sig) = self.import(m, &iface, "resolve-id")?;
        let ret = self.types.result_of(&iface, "resolve-id")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("resolve-id gives nothing")?)?;
        let rp = Self::alloc(b, self.types.size(&ret).max(24), 8);
        let args = vec![l(peer), l(high), l(low), l(id), l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        // Ok (0), and some (1).
        let tag = b.load(MemTy::U8, l(rp), 0);
        let is_ok = b.un(UnOp::Eqz, ValTy::I32, l(tag));
        let some = b.load(MemTy::U8, l(rp), po);
        let found = b.bin32(BinOp::And, l(is_ok), l(some));
        let handle = b.load(MemTy::I64, l(rp), po + opt_po);
        let durable = b.load(MemTy::I64, l(rp), po + opt_po + 8);
        Ok((found, handle, durable))
    }

    /// The id this connection's server knows client entity `handle` by
    /// (`client-ids.of`) [D1]: whether there is one, and the id. None for an entity
    /// the server did not send, or one that is gone.
    fn id_of(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        handle: Local,
    ) -> Result<(Local, Local), String> {
        let iface = format!("manifold:entity/client-ids@{}", self.resolved.version);
        let (of, sig) = self.import(m, &iface, "of")?;
        let ret = self.types.result_of(&iface, "of")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self.types.option_payload(&ok.ok_or("of gives nothing")?)?;
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: of,
            args,
            results: vec![],
        });
        let tag = b.load(MemTy::U8, l(rp), 0);
        let is_ok = b.un(UnOp::Eqz, ValTy::I32, l(tag));
        let some = b.load(MemTy::U8, l(rp), po);
        let found = b.bin32(BinOp::And, l(is_ok), l(some));
        let id = b.load(MemTy::I32, l(rp), po + opt_po);
        Ok((found, id))
    }

    /// [`SEND`] for request `h` of component `comp`: each value as client code sends
    /// it (an int zigzag LEB128, a float's eight bytes, a bool's byte, a string's
    /// length and bytes, a case's index; an optional's tag byte first; a place's
    /// three numbers, and an entity's id as LEB128 [D1]), then
    /// `requests.send` with the component's key and the request's name. A string past
    /// [`STRING_BYTES`] sends nothing (the server would drop it), and a refusal (too
    /// many, too far, not declared) is dropped: requests give nothing back.
    pub(crate) fn send_fn(
        &self,
        m: &mut Module,
        comp: &patina_sema::UnitSig,
        h: &HandlerSig,
    ) -> Result<Function, String> {
        let request = h.request.clone().unwrap_or_default();
        let (iface, func) = self.host_fn("Client", "request")?;
        let (send, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        let tys: Vec<Ty> = h.params.iter().skip(1).map(|p| p.ty).collect();
        let mut params: Vec<ValTy> = Vec::new();
        for t in &tys {
            params.extend(patina_ir::lower::flat(*t));
        }
        params.extend([ValTy::I64, ValTy::I64]);
        let mut b = FnBuilder::new(
            format!("{SEND}{}.{request}", comp.name),
            params.clone(),
            vec![],
        );
        let vals: Vec<Local> = (0..params.len()).map(|i| b.param(i)).collect();
        let handle = vals[vals.len() - 2];
        // The most bytes: fixed for numbers, a string's own length besides.
        let size = b.set(ValTy::I32, Expr::Op(i32c(1)));
        let mut k = 0;
        for t in &tys {
            let (inner, tagged) = match t {
                Ty::Opt(i) => (**i, !i.has_niche()),
                t => (*t, false),
            };
            let fixed = 1 + match inner {
                Ty::Str | Ty::Text => 5,
                Ty::Float => 8,
                // A place's three numbers [D1].
                t if place(t) => 30,
                _ => 10,
            };
            b.assign(
                size,
                Expr::Bin(BinOp::Add, ValTy::I32, l(size), i32c(fixed)),
            );
            if matches!(inner, Ty::Str | Ty::Text) {
                let len = vals[k + usize::from(tagged) + 1];
                let long = b.bin32(BinOp::LtU, i32c(STRING_BYTES as i32), l(len));
                b.if_(l(long), |b| b.ret(vec![]));
                b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(len)));
            }
            k += patina_ir::lower::flat(*t).len();
        }
        // An entity goes as the id this connection's server knows it by: one the
        // server did not send (a client-only one), or one that is gone, sends
        // nothing [D1].
        let mut ids: Vec<Option<Local>> = Vec::new();
        let mut k = 0;
        for t in &tys {
            ids.push(match t {
                t if t.is_carrier() => {
                    let (found, id) = self.id_of(m, &mut b, vals[k])?;
                    let missing = b.un(UnOp::Eqz, ValTy::I32, l(found));
                    b.if_(l(missing), |b| b.ret(vec![]));
                    Some(id)
                }
                _ => None,
            });
            k += patina_ir::lower::flat(*t).len();
        }
        let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        let mut k = 0;
        for (t, id) in tys.iter().zip(&ids) {
            let width = patina_ir::lower::flat(*t).len();
            let v = &vals[k..k + width];
            k += width;
            if let Some(id) = id {
                let n = b.un(UnOp::ExtendU, ValTy::I32, l(*id));
                crate::client::leb_u64(&mut b, q, n);
                continue;
            }
            match t {
                Ty::Opt(inner) if inner.has_niche() => {
                    // Its none is its niche: the tag byte, then the value.
                    let none = patina_ir::lower::none_of(*t);
                    let is_none = b.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Eq, ValTy::I32, l(v[0]), none[0].clone()),
                    );
                    let some = b.un(UnOp::Eqz, ValTy::I32, l(is_none));
                    b.store(MemTy::U8, l(q), 0, l(some));
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                    let inner: Ty = **inner;
                    b.if_(l(some), |b| Self::send_value(b, q, inner, v));
                }
                Ty::Opt(inner) => {
                    b.store(MemTy::U8, l(q), 0, l(v[0]));
                    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                    let inner: Ty = **inner;
                    b.if_(l(v[0]), |b| Self::send_value(b, q, inner, &v[1..]));
                }
                t => Self::send_value(&mut b, q, *t, v),
            }
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let key = format!("{}:{}", self.mod_id, crate::decls::snake(&comp.name));
        let key_d = m.data(key.as_bytes().to_vec());
        let req_d = m.data(request.as_bytes().to_vec());
        let rp = Self::answer_area(m, self.types.size(&ret).max(16));
        let args = vec![
            l(handle),
            Operand::Data(key_d),
            i32c(key.len() as i32),
            Operand::Data(req_d),
            i32c(request.len() as i32),
            l(buf),
            l(len),
            rp,
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: send,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// One value of a request at `q`, which ends past it.
    fn send_value(b: &mut FnBuilder, q: Local, ty: Ty, v: &[Local]) {
        match ty {
            Ty::Int => {
                let twice = b.bin64(BinOp::Shl, l(v[0]), i64c(1));
                let sign = b.bin64(BinOp::ShrS, l(v[0]), i64c(63));
                let z = b.bin64(BinOp::Xor, l(twice), l(sign));
                crate::client::leb_u64(b, q, z);
            }
            Ty::Float => {
                b.store(MemTy::F64, l(q), 0, l(v[0]));
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(8)));
            }
            // A place's three numbers, each as a `float` or an `int` is [D1].
            Ty::Host(h) if place(ty) => {
                let part = if h.repr.is_layout("point") {
                    Ty::Float
                } else {
                    Ty::Int
                };
                for x in v.iter().take(3) {
                    Self::send_value(b, q, part, std::slice::from_ref(x));
                }
            }
            Ty::Bool => {
                b.store(MemTy::U8, l(q), 0, l(v[0]));
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
            }
            Ty::Str | Ty::Text => {
                let n = b.un(UnOp::ExtendU, ValTy::I32, l(v[1]));
                crate::client::leb_u64(b, q, n);
                b.emit(Inst::Copy {
                    dst: l(q),
                    src: l(v[0]),
                    len: l(v[1]),
                });
                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(v[1])));
            }
            // A case, by its index.
            _ => {
                let n = b.un(UnOp::ExtendU, ValTy::I32, l(v[0]));
                crate::client::leb_u64(b, q, n);
            }
        }
    }

    /// `diagnostics.log` and its arguments for [`not_utf8_words`]: a warning, at the
    /// request's handler [N08].
    fn refused_words(
        &self,
        m: &mut Module,
        r: &RequestDispatch<'_>,
        b: &FnBuilder,
    ) -> Result<(patina_ir::Callee, Vec<Operand>), String> {
        let component = r.handler.qualified.split('.').next().unwrap_or_default();
        let text = not_utf8_words(component, r.name());
        self.warn_at_handler(m, r, b, text)
    }

    /// `diagnostics.log` and its arguments for `text`: a warning, at the request's
    /// handler [N08; items-screens-1].
    fn warn_at_handler(
        &self,
        m: &mut Module,
        r: &RequestDispatch<'_>,
        b: &FnBuilder,
        text: String,
    ) -> Result<(patina_ir::Callee, Vec<Operand>), String> {
        let diag = format!("manifold:core/diagnostics@{}", self.resolved.version);
        let (log, sig) = self.import(m, &diag, "log")?;
        let level = self.types.param_of(&diag, "log", "level")?;
        let warn = self.types.case(&level, "warn")?;
        let at = self.types.param_of(&diag, "log", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let len = text.len() as i32;
        let data = m.data(text.into_bytes());
        let pos = m.labels[r.label as usize].pos;
        let site = m.site(pos);
        // (level, message, at: mapped(site)): the site's number is the first of the
        // variant's flat values, and any after it are nothing.
        let mut args = vec![
            i32c(warn as i32),
            Operand::Data(data),
            i32c(len),
            i32c(mapped as i32),
        ];
        let first = args.len();
        for (k, t) in sig.params.iter().enumerate().skip(first) {
            args.push(match (k == first, t) {
                (true, ValTy::I64) => i64c(i64::from(site)),
                (true, _) => i32c(site as i32),
                (false, ValTy::I64) => i64c(0),
                (false, _) => i32c(0),
            });
        }
        self.checked(&sig, &args, b)?;
        Ok((log, args))
    }

    /// A `HostEvent::Request` record at `p`, read field by field: the entity it is
    /// about found by its durable id, and the request run where its component and
    /// name are one of the mod's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn request_record(
        &self,
        b: &mut FnBuilder,
        fields: &[Field],
        p: Local,
        bundle: Local,
        requests: &[RequestDispatch<'_>],
        names: &[(patina_ir::DataId, String)],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let (mut peer, mut player, mut subject, mut component) = (None, None, None, None);
        let (mut request, mut args, mut screen) = (None, None, None);
        for f in fields {
            match f.name.as_str() {
                "peer" => peer = Some(read_varint(b, p)),
                // Sixteen bytes: the id's halves, big-endian.
                "player" => {
                    let high = read_be64(b, p);
                    let low = read_be64(b, p);
                    player = Some((high, low));
                }
                "subject" => subject = Some(read_varint(b, p)),
                "component" => {
                    let plain = match &f.ty {
                        STy::Prim(Prim::U64) => true,
                        STy::Ref(r) => {
                            let fs = self.bundle.schemas.fields(r)?;
                            fs.len() == 1 && matches!(fs[0].ty, STy::Prim(Prim::U64))
                        }
                        _ => false,
                    };
                    if !plain {
                        return Err("a request's component is not a type id".into());
                    }
                    component = Some(read_varint(b, p));
                }
                "request" | "args" => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    if f.name == "request" {
                        request = Some((at, n));
                    } else {
                        args = Some((at, n));
                    }
                }
                "from_screen" => {
                    let v = b.load(MemTy::U8, l(p), 0);
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    screen = Some(v);
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (
            Some(peer),
            Some((high, low)),
            Some(subject),
            Some(component),
            Some((rp, rn)),
            Some((ap, an)),
            Some(screen),
        ) = (peer, player, subject, component, request, args, screen)
        else {
            return Err("a request's record lacks one of its fields".into());
        };
        // The entity it is about; none, or one that is gone, hears nothing.
        let target = b.call_fn(task_rt::AGAIN, vec![l(subject)], &[ValTy::I64])[0];
        let none = b.bin64(BinOp::Eq, l(target), i64c(0));
        let gone = b.bin64(BinOp::Eq, l(target), i64c(task_rt::GONE));
        let neither = b.bin32(BinOp::Or, l(none), l(gone));
        let there = b.un(UnOp::Eqz, ValTy::I32, l(neither));
        b.if_(l(there), |b| {
            for (r, (data, key)) in requests.iter().zip(names) {
                let want = crate::decls::type_id(key) as i64;
                let same_c = b.bin64(BinOp::Eq, l(component), i64c(want));
                let same_n = b.call_fn(
                    runtime::STR_EQ,
                    vec![
                        l(rp),
                        l(rn),
                        Operand::Data(*data),
                        i32c(r.name().len() as i32),
                    ],
                    &[ValTy::I32],
                )[0];
                let both = b.bin32(BinOp::And, l(same_c), l(same_n));
                b.if_(l(both), |b| {
                    b.call_fn(
                        &request_name(&frames[r.component], r.name()),
                        vec![
                            l(bundle),
                            l(target),
                            l(subject),
                            l(peer),
                            l(high),
                            l(low),
                            l(ap),
                            l(an),
                            l(screen),
                        ],
                        &[],
                    );
                });
            }
        });
        Ok(())
    }
}
