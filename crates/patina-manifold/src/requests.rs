//! Requests [A7]: what a player's client code or screen asks of a component. The
//! engine delivers each as host event `Request`, a record of who sent it (their
//! connection and durable id), the entity it is about, the component, the request's
//! name and its values' bytes, and whether a screen sent it. The engine does not
//! look at the values: this module decodes them itself, from client code's postcard
//! in the handler's order or from a screen's `BindingValue`s, and runs the
//! component's handler on that entity, the sender first. A request whose values
//! are not exactly the handler's (a wrong kind, too few, bytes left over) is
//! dropped: it is marked handled, and the handler never sees it.

use patina_host::schema::{Field, Prim, Ty as STy};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::task_rt;
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy, runtime};
use patina_sema::{HandlerSig, Ty};

use crate::codec::{Skips, read_varint, read_varint32};
use crate::glue::{Frame, Glue};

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
        let (c, s) = match p.ty {
            Ty::Int => (10, 6),
            Ty::Float => (8, 5),
            Ty::Bool => (1, 2),
            Ty::Str => (5 + STRING_BYTES, 6 + STRING_BYTES),
            _ => (5, 6),
        };
        client += c;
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
/// [`STR`], [`CASE`]) with, for a case, how many cases its enum has above it.
/// Each value goes to sixteen bytes of `out`: a number or a case at the start, a
/// string's address there and its length eight bytes on. Not ok when the bytes are
/// not exactly those values, in either form.
pub const VALUES: &str = "patina.request.values";

/// A value's kind in a handler's table.
pub const INT: u32 = 0;
pub const FLOAT: u32 = 1;
pub const BOOL: u32 = 2;
pub const STR: u32 = 3;
pub const CASE: u32 = 4;

/// A handler's table for [`VALUES`]: a `u32` a value.
pub fn kinds(r: &RequestDispatch<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    for (p, cases) in r.handler.params.iter().skip(1).zip(&r.cases) {
        let kind = match p.ty {
            Ty::Int => INT,
            Ty::Float => FLOAT,
            Ty::Bool => BOOL,
            Ty::Str => STR,
            _ => CASE | (cases << 8),
        };
        out.extend_from_slice(&kind.to_le_bytes());
    }
    out
}

/// [`VALUES`].
pub fn values_fn() -> Function {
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
    // A screen's: a list as long as the handler's values.
    b.if_(l(screen), |b| {
        let c = read_varint32(b, p);
        let same = b.bin32(BinOp::Eq, l(c), l(count));
        and(b, ok, same);
    });
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let slot = b.set(ValTy::I32, Expr::Op(l(out)));
    let table = b.set(ValTy::I32, Expr::Op(l(kinds)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(count));
        b.emit(Inst::BrIf(l(done), 1));
        let word = b.load(MemTy::I32, l(table), 0);
        let kind = b.bin32(BinOp::And, l(word), i32c(0xff));
        let cases = b.bin32(BinOp::ShrU, l(word), i32c(8));
        let is = |b: &mut FnBuilder, k: u32| b.bin32(BinOp::Eq, l(kind), i32c(k as i32));
        // A screen sends each value with its kind: the one the handler wants.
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
            and(b, ok, fits);
        });
        let k_int = is(b, INT);
        let k_float = is(b, FLOAT);
        let k_bool = is(b, BOOL);
        let k_str = is(b, STR);
        let k_case = is(b, CASE);
        b.if_(l(k_int), |b| {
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
        let within = b.bin32(BinOp::GeU, l(end), l(p));
        and(b, ok, within);
        b.assign(slot, Expr::Bin(BinOp::Add, ValTy::I32, l(slot), i32c(16)));
        b.assign(table, Expr::Bin(BinOp::Add, ValTy::I32, l(table), i32c(4)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let all = b.bin32(BinOp::Eq, l(p), l(end));
    and(&mut b, ok, all);
    b.ret(vec![l(ok)]);
    b.finish()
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
    /// entity's frames, and what it changed is written back.
    pub fn request_fn(
        &self,
        m: &mut Module,
        r: &RequestDispatch<'_>,
        frames: &[Frame<'_>],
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
        let size = 16 * tys.len() as i32;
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
                i32c(tys.len() as i32),
                l(out),
            ],
            &[ValTy::I32],
        )[0];
        let bad = b.un(UnOp::Eqz, ValTy::I32, l(ok));
        b.if_(l(bad), |b| b.ret(vec![]));
        // Each value from its sixteen bytes.
        let mut outs: Vec<Local> = Vec::new();
        for (k, ty) in tys.iter().enumerate() {
            let at = 16 * k as u32;
            match ty {
                Ty::Int => outs.push(b.load(MemTy::I64, l(out), at)),
                Ty::Float => outs.push(b.load(MemTy::F64, l(out), at)),
                Ty::Str => {
                    outs.push(b.load(MemTy::I32, l(out), at));
                    outs.push(b.load(MemTy::I32, l(out), at + 8));
                }
                _ => outs.push(b.load(MemTy::I32, l(out), at)),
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
        b.call_fn(&r.handler.qualified, args, &[]);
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
