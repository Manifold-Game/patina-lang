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
use patina_ir::lower::{flat, task_rt};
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
const U16: i32 = 0;
const U32: i32 = 1;
const F32: i32 = 2;
const BOOL: i32 = 3;
const STR: i32 = 4;

fn and(b: &mut FnBuilder, ok: Local, cond: Local) {
    b.assign(ok, Expr::Bin(BinOp::And, ValTy::I32, l(ok), l(cond)));
}

/// A string's bytes at `p`, its length read first: within `end`, else not ok.
fn string(b: &mut FnBuilder, p: Local, end: Local, ok: Local, out: &[Local]) {
    let n = read_varint32(b, p);
    let room = b.bin32(BinOp::Sub, l(end), l(p));
    let fits = b.bin32(BinOp::GeU, l(room), l(n));
    and(b, ok, fits);
    b.assign(out[0], Expr::Op(l(p)));
    b.assign(out[1], Expr::Op(l(n)));
    b.if_else(
        l(fits),
        |b| b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n))),
        |b| b.assign(p, Expr::Op(l(end))),
    );
}

/// Client code's values: postcard, in the handler's order.
fn decode_client(
    b: &mut FnBuilder,
    tys: &[Ty],
    cases: &[u32],
    outs: &[Vec<Local>],
    at: Local,
    n: Local,
) -> Local {
    let p = b.set(ValTy::I32, Expr::Op(l(at)));
    let end = b.bin32(BinOp::Add, l(at), l(n));
    let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
    for ((ty, out), cases) in tys.iter().zip(outs).zip(cases) {
        match ty {
            Ty::Int => {
                let u = read_varint(b, p);
                let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                let low = b.bin64(BinOp::And, l(u), i64c(1));
                let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
                b.assign(out[0], Expr::Bin(BinOp::Xor, ValTy::I64, l(half), l(neg)));
            }
            Ty::Float => {
                let v = b.load(MemTy::F64, l(p), 0);
                b.assign(out[0], Expr::Op(l(v)));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)));
            }
            Ty::Bool => {
                let v = b.load(MemTy::U8, l(p), 0);
                let bit = b.bin32(BinOp::GeU, i32c(1), l(v));
                and(b, ok, bit);
                b.assign(out[0], Expr::Op(l(v)));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
            }
            Ty::Str => string(b, p, end, ok, out),
            _ => {
                let v = read_varint32(b, p);
                let case = b.bin32(BinOp::LtU, l(v), i32c(*cases as i32));
                and(b, ok, case);
                b.assign(out[0], Expr::Op(l(v)));
            }
        }
        let within = b.bin32(BinOp::GeU, l(end), l(p));
        and(b, ok, within);
    }
    let all = b.bin32(BinOp::Eq, l(p), l(end));
    and(b, ok, all);
    ok
}

/// A screen's values: a list of `BindingValue`s, one for each of the handler's,
/// each of the kind it wants.
fn decode_screen(
    b: &mut FnBuilder,
    tys: &[Ty],
    cases: &[u32],
    outs: &[Vec<Local>],
    at: Local,
    n: Local,
) -> Local {
    let p = b.set(ValTy::I32, Expr::Op(l(at)));
    let end = b.bin32(BinOp::Add, l(at), l(n));
    let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
    let count = read_varint32(b, p);
    let same = b.bin32(BinOp::Eq, l(count), i32c(tys.len() as i32));
    and(b, ok, same);
    for ((ty, out), cases) in tys.iter().zip(outs).zip(cases) {
        let tag = read_varint32(b, p);
        let is = |b: &mut FnBuilder, case: i32| b.bin32(BinOp::Eq, l(tag), i32c(case));
        match ty {
            // A whole number: a `U16` or a `U32`, as the screen sends it.
            Ty::Int | Ty::Enum(_) => {
                let a = is(b, U16);
                let c = is(b, U32);
                let either = b.bin32(BinOp::Or, l(a), l(c));
                and(b, ok, either);
                let v = read_varint(b, p);
                if let Ty::Enum(_) = ty {
                    let w = b.un(UnOp::Wrap, ValTy::I64, l(v));
                    let case = b.bin32(BinOp::LtU, l(w), i32c(*cases as i32));
                    and(b, ok, case);
                    b.assign(out[0], Expr::Op(l(w)));
                } else {
                    b.assign(out[0], Expr::Op(l(v)));
                }
            }
            Ty::Float => {
                let c = is(b, F32);
                and(b, ok, c);
                let bits = b.load(MemTy::I32, l(p), 0);
                let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
                b.assign(out[0], Expr::Op(l(v)));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
            }
            Ty::Bool => {
                let c = is(b, BOOL);
                and(b, ok, c);
                let v = b.load(MemTy::U8, l(p), 0);
                let bit = b.bin32(BinOp::GeU, i32c(1), l(v));
                and(b, ok, bit);
                b.assign(out[0], Expr::Op(l(v)));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
            }
            _ => {
                let c = is(b, STR);
                and(b, ok, c);
                string(b, p, end, ok, out);
            }
        }
        let within = b.bin32(BinOp::GeU, l(end), l(p));
        and(b, ok, within);
    }
    let all = b.bin32(BinOp::Eq, l(p), l(end));
    and(b, ok, all);
    ok
}

/// Eight bytes at `p` as a big-endian `u64` (a durable id's half), advancing it.
fn read_be64(b: &mut FnBuilder, p: Local) -> Local {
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
        let outs: Vec<Vec<Local>> = tys
            .iter()
            .map(|t| flat(*t).into_iter().map(|vt| b.local(vt)).collect())
            .collect();
        let ok = b.local(ValTy::I32);
        b.if_else(
            l(screen),
            |b| {
                let r2 = decode_screen(b, &tys, &r.cases, &outs, at, n);
                b.assign(ok, Expr::Op(l(r2)));
            },
            |b| {
                let r2 = decode_client(b, &tys, &r.cases, &outs, at, n);
                b.assign(ok, Expr::Op(l(r2)));
            },
        );
        let bad = b.un(UnOp::Eqz, ValTy::I32, l(ok));
        b.if_(l(bad), |b| b.ret(vec![]));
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
        args.extend(outs.iter().flatten().map(|x| l(*x)));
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
