//! Lowering a typed body to PIR.
//!
//! A handler becomes one function: `Counter.use(frame, self_handle, self_id,
//! params…)`. `frame` points at the component's state frame ([`crate::frame`]);
//! `self_handle` and `self_id` are the entity the run is about; the event's values
//! follow, flattened. Statements start with a [`Inst::Pos`], so the line table has a
//! row for each. Integer arithmetic that overflows faults (decisions, "Types and
//! values": the run fails, the same way in dev and release); `div` and `%` round down
//! [B8] and fault on a zero divisor, saying so before they trap.
//!
//! Data segments and fault sites are numbered within the function; the module that
//! takes the function renumbers them ([`Lowered`]), so a function lowered once is
//! reused in any module.

use patina_sema::thir::{BinOp as TB, Expr as TE, ExprKind as TK, Place, Stmt, UnOp as TU};
use patina_sema::{Ty, TypedBody};
use patina_syntax::{LineIndex, TextRange};

use crate::frame::FrameLayout;
use crate::{BinOp, DataId, Expr, Function, Inst, Local, MemTy, Operand, SrcPos, UnOp, ValTy};

/// A lowered function with its own data segments and fault sites.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lowered {
    pub function: Function,
    /// Data segments, by the `DataId`s the function uses.
    pub data: Vec<Vec<u8>>,
    /// Fault sites, by the site numbers the function uses.
    pub sites: Vec<SrcPos>,
    /// The handler's cost label: its name and where it is declared.
    pub label: (String, SrcPos),
}

/// The machine values a language type is flattened into.
pub fn flat(ty: Ty) -> Vec<ValTy> {
    match ty {
        Ty::Int => vec![ValTy::I64],
        Ty::Bool => vec![ValTy::I32],
        Ty::Str | Ty::Text => vec![ValTy::I32, ValTy::I32],
        Ty::Entity => vec![ValTy::I64, ValTy::I64],
        // peer, durable id high and low.
        Ty::Player => vec![ValTy::I64, ValTy::I64, ValTy::I64],
        Ty::Unit | Ty::Error => vec![],
    }
}

/// The parameters every handler takes before the event's values.
pub const HANDLER_PREFIX: [ValTy; 3] = [ValTy::I32, ValTy::I64, ValTy::I64];

pub fn lower_handler(
    body: &TypedBody,
    layout: &FrameLayout,
    index: &LineIndex,
    file: u32,
) -> Lowered {
    let mut params: Vec<ValTy> = HANDLER_PREFIX.to_vec();
    for p in &body.params {
        params.extend(flat(body.local(*p).ty));
    }
    let mut f = Function::new(body.qualified.clone(), params, vec![]);
    let pos = |r: TextRange| {
        let lc = index.line_col(r.start);
        SrcPos {
            file,
            line: lc.line,
            col: lc.col,
        }
    };
    f.decl = Some(pos(body.header));
    // THIR locals to PIR slots: parameters take the function's parameters.
    let mut slots: Vec<Vec<Local>> = vec![Vec::new(); body.locals.len()];
    let mut next = HANDLER_PREFIX.len() as u32;
    for p in &body.params {
        let n = flat(body.local(*p).ty).len() as u32;
        slots[p.0 as usize] = (next..next + n).map(Local).collect();
        next += n;
    }
    let mut lw = Lw {
        f,
        layout,
        index,
        file,
        slots,
        data: Vec::new(),
        sites: Vec::new(),
        out: vec![Vec::new()],
        locals: &body.locals,
    };
    for s in &body.stmts {
        lw.stmt(s);
    }
    let code = lw.out.pop().expect("the body");
    lw.f.body = code;
    Lowered {
        label: (body.qualified.clone(), pos(body.header)),
        function: lw.f,
        data: lw.data,
        sites: lw.sites,
    }
}

struct Lw<'a> {
    f: Function,
    layout: &'a FrameLayout,
    index: &'a LineIndex,
    file: u32,
    slots: Vec<Vec<Local>>,
    data: Vec<Vec<u8>>,
    sites: Vec<SrcPos>,
    /// Instruction lists being filled, innermost last.
    out: Vec<Vec<Inst>>,
    locals: &'a [patina_sema::thir::Local],
}

const FRAME: Local = Local(0);
const SELF_ID: Local = Local(2);

impl Lw<'_> {
    fn emit(&mut self, i: Inst) {
        self.out.last_mut().expect("an open list").push(i);
    }

    fn pos(&self, r: TextRange) -> SrcPos {
        let lc = self.index.line_col(r.start);
        SrcPos {
            file: self.file,
            line: lc.line,
            col: lc.col,
        }
    }

    fn temp(&mut self, ty: ValTy) -> Local {
        self.f.local(ty)
    }

    fn set(&mut self, ty: ValTy, e: Expr) -> Operand {
        let t = self.temp(ty);
        self.emit(Inst::Set(t, e));
        Operand::Local(t)
    }

    fn data(&mut self, bytes: Vec<u8>) -> DataId {
        if let Some(i) = self.data.iter().position(|d| *d == bytes) {
            return DataId(i as u32);
        }
        self.data.push(bytes);
        DataId(self.data.len() as u32 - 1)
    }

    fn fault_if(&mut self, cond: Operand, reason: String, at: TextRange) {
        let pos = self.pos(at);
        self.sites.push(pos);
        let site = self.sites.len() as u32 - 1;
        self.emit(Inst::If {
            cond,
            then: vec![Inst::Fault {
                site,
                reason,
                subject: Some(Operand::Local(SELF_ID)),
            }],
            otherwise: vec![],
        });
    }

    fn block(&mut self, stmts: &[Stmt]) -> Vec<Inst> {
        self.out.push(Vec::new());
        for s in stmts {
            self.stmt(s);
        }
        self.out.pop().expect("the block")
    }

    fn stmt(&mut self, s: &Stmt) {
        let p = self.pos(s.range());
        self.emit(Inst::Pos(p));
        match s {
            Stmt::Let { local, init, .. } => {
                let vals = self.expr(init);
                let tys = flat(self.locals[local.0 as usize].ty);
                let mut ls = Vec::new();
                for (v, ty) in vals.into_iter().zip(tys) {
                    let l = self.temp(ty);
                    self.emit(Inst::Set(l, Expr::Op(v)));
                    ls.push(l);
                }
                self.slots[local.0 as usize] = ls;
            }
            Stmt::Assign {
                place, op, value, ..
            } => {
                let rhs = self.expr(value);
                let new = match op {
                    None => rhs,
                    Some(bop) => {
                        let cur = self.read_place(*place);
                        vec![self.int_op(*bop, cur[0].clone(), rhs[0].clone(), value.range)]
                    }
                };
                self.write_place(*place, new);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                let c = self.expr(cond);
                let then = self.block(then);
                let otherwise = self.block(otherwise);
                self.emit(Inst::If {
                    cond: c[0].clone(),
                    then,
                    otherwise,
                });
            }
            Stmt::Expr(e) => {
                self.expr(e);
            }
            Stmt::Return { .. } => self.emit(Inst::Return(vec![])),
        }
    }

    fn read_place(&mut self, place: Place) -> Vec<Operand> {
        match place {
            Place::Local(id) => self.slots[id.0 as usize]
                .iter()
                .map(|l| Operand::Local(*l))
                .collect(),
            Place::Var(i) => self.load_var(i),
        }
    }

    fn write_place(&mut self, place: Place, vals: Vec<Operand>) {
        match place {
            Place::Local(id) => {
                let ls = self.slots[id.0 as usize].clone();
                for (l, v) in ls.into_iter().zip(vals) {
                    self.emit(Inst::Set(l, Expr::Op(v)));
                }
            }
            Place::Var(i) => {
                let slot = self.layout.slots[i];
                match slot.ty {
                    Ty::Int => self.emit(Inst::Store {
                        ty: MemTy::I64,
                        addr: Operand::Local(FRAME),
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Ty::Bool => self.emit(Inst::Store {
                        ty: MemTy::I32,
                        addr: Operand::Local(FRAME),
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Ty::Str | Ty::Text => {
                        for (k, v) in vals.into_iter().enumerate() {
                            self.emit(Inst::Store {
                                ty: MemTy::I32,
                                addr: Operand::Local(FRAME),
                                offset: slot.offset + 4 * k as u32,
                                value: v,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn load_var(&mut self, i: usize) -> Vec<Operand> {
        let slot = self.layout.slots[i];
        let load = |ty, offset| Expr::Load {
            ty,
            addr: Operand::Local(FRAME),
            offset,
        };
        match slot.ty {
            Ty::Int => vec![self.set(ValTy::I64, load(MemTy::I64, slot.offset))],
            Ty::Bool => vec![self.set(ValTy::I32, load(MemTy::I32, slot.offset))],
            Ty::Str | Ty::Text => vec![
                self.set(ValTy::I32, load(MemTy::I32, slot.offset)),
                self.set(ValTy::I32, load(MemTy::I32, slot.offset + 4)),
            ],
            _ => vec![],
        }
    }

    /// An integer operation, with the faults the language defines.
    fn int_op(&mut self, op: TB, a: Operand, b: Operand, at: TextRange) -> Operand {
        let simple = match op {
            TB::Add => Some(BinOp::Add),
            TB::Sub => Some(BinOp::Sub),
            TB::Mul => Some(BinOp::Mul),
            _ => None,
        };
        if let Some(o) = simple {
            let r = self.set(ValTy::I64, Expr::Bin(o, ValTy::I64, a.clone(), b.clone()));
            let over = match op {
                TB::Add => self.add_overflowed(a, b, r.clone()),
                TB::Sub => self.sub_overflowed(a, b, r.clone()),
                _ => self.mul_overflowed(a, b, r.clone()),
            };
            self.fault_if(
                over,
                format!(
                    "`{}` overflowed: the result doesn't fit in an int",
                    op.symbol()
                ),
                at,
            );
            return r;
        }
        match op {
            TB::Div | TB::Rem => {
                let zero = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I64, b.clone()));
                let what = if op == TB::Div { "`div`" } else { "`%`" };
                self.fault_if(zero, format!("{what} by zero"), at);
                let min = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, a.clone(), Operand::I64(i64::MIN)),
                );
                let neg1 = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(-1)),
                );
                let both = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, min, neg1));
                if op == TB::Div {
                    self.fault_if(
                        both,
                        "`div` overflowed: the smallest int divided by -1".into(),
                        at,
                    );
                    // Truncated quotient, then one less when the signs differ and
                    // something was left over: rounding down.
                    let q = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::DivS, ValTy::I64, a.clone(), b.clone()),
                    );
                    let r = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::RemS, ValTy::I64, a.clone(), b.clone()),
                    );
                    let fix = self.round_down_needed(r, b);
                    let fix64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, fix));
                    self.set(ValTy::I64, Expr::Bin(BinOp::Sub, ValTy::I64, q, fix64))
                } else {
                    // MIN % -1 is 0; wasm traps on it, so answer it directly.
                    let out = self.temp(ValTy::I64);
                    let r = self.temp(ValTy::I64);
                    self.out.push(Vec::new());
                    self.emit(Inst::Set(
                        r,
                        Expr::Bin(BinOp::RemS, ValTy::I64, a.clone(), b.clone()),
                    ));
                    let fix = self.round_down_needed(Operand::Local(r), b.clone());
                    let fix64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, fix));
                    let add = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::Mul, ValTy::I64, fix64, b.clone()),
                    );
                    self.emit(Inst::Set(
                        out,
                        Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(r), add),
                    ));
                    let otherwise = self.out.pop().expect("the branch");
                    self.emit(Inst::If {
                        cond: both,
                        then: vec![Inst::Set(out, Expr::Op(Operand::I64(0)))],
                        otherwise,
                    });
                    Operand::Local(out)
                }
            }
            _ => unreachable!("not an int operation: {op:?}"),
        }
    }

    /// Whether `a + b`, which wrapped to `r`, overflowed: both operands have the
    /// same sign and the result's differs, `((a ^ r) & (b ^ r)) < 0`.
    fn add_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let ar = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, r.clone()));
        let br = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, b, r));
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ar, br));
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        )
    }

    /// Whether `a - b`, which wrapped to `r`, overflowed: the operands' signs differ
    /// and the result's differs from `a`'s, `((a ^ b) & (a ^ r)) < 0`.
    fn sub_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let ab = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a.clone(), b));
        let ar = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, r));
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ab, ar));
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        )
    }

    /// Whether `a * b`, which wrapped to `r`, overflowed. With `a` 0 it cannot; with
    /// `a` -1 it does only for the smallest int; otherwise it did when `r div a`
    /// is not `b` (a division that cannot trap: `a` is neither 0 nor -1).
    fn mul_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let out = self.temp(ValTy::I32);
        self.emit(Inst::Set(out, Expr::Op(Operand::I32(0))));
        let zero = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I64, a.clone()));
        let neg1 = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, a.clone(), Operand::I64(-1)),
        );
        // a == -1: overflow exactly when b is the smallest int.
        self.out.push(Vec::new());
        let min = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(i64::MIN)),
        );
        self.emit(Inst::Set(out, Expr::Op(min)));
        let when_neg1 = self.out.pop().expect("the branch");
        // Otherwise: r div a != b.
        self.out.push(Vec::new());
        let q = self.set(ValTy::I64, Expr::Bin(BinOp::DivS, ValTy::I64, r, a));
        let differs = self.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::I64, q, b));
        self.emit(Inst::Set(out, Expr::Op(differs)));
        let otherwise = self.out.pop().expect("the branch");
        self.emit(Inst::If {
            cond: zero,
            then: vec![],
            otherwise: vec![Inst::If {
                cond: neg1,
                then: when_neg1,
                otherwise,
            }],
        });
        Operand::Local(out)
    }

    /// `r != 0 && (r < 0) != (b < 0)`, as an `i32`.
    fn round_down_needed(&mut self, r: Operand, b: Operand) -> Operand {
        let nz = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I64, r.clone(), Operand::I64(0)),
        );
        let rneg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, r, Operand::I64(0)),
        );
        let bneg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, b, Operand::I64(0)),
        );
        let differ = self.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::I32, rneg, bneg));
        self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, nz, differ))
    }

    fn expr(&mut self, e: &TE) -> Vec<Operand> {
        match &e.kind {
            TK::Int(n) => vec![Operand::I64(*n)],
            TK::Bool(b) => vec![Operand::I32(i32::from(*b))],
            TK::Str(s) => {
                let len = s.len() as i32;
                let d = self.data(s.as_bytes().to_vec());
                vec![Operand::Data(d), Operand::I32(len)]
            }
            TK::Local(id) => self.slots[id.0 as usize]
                .iter()
                .map(|l| Operand::Local(*l))
                .collect(),
            TK::Var(i) => self.load_var(*i),
            TK::Unary(op, x) => {
                let v = self.expr(x);
                match op {
                    TU::Neg => {
                        let min = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::Eq, ValTy::I64, v[0].clone(), Operand::I64(i64::MIN)),
                        );
                        self.fault_if(
                            min,
                            "`-` overflowed: the smallest int has no positive int".into(),
                            e.range,
                        );
                        vec![self.set(
                            ValTy::I64,
                            Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), v[0].clone()),
                        )]
                    }
                    TU::Not => {
                        vec![self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, v[0].clone()))]
                    }
                }
            }
            TK::Binary(op, a, b) => self.binary(*op, a, b, e.range),
            TK::HostCall {
                binding,
                receiver,
                args,
            } => {
                let mut flat_args = self.expr(receiver);
                for a in args {
                    flat_args.extend(self.expr(a));
                }
                let results: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                self.emit(Inst::HostCall {
                    binding: *binding,
                    args: flat_args,
                    results: results.clone(),
                });
                results.into_iter().map(Operand::Local).collect()
            }
            TK::Error => vec![],
        }
    }

    fn binary(&mut self, op: TB, a: &TE, b: &TE, at: TextRange) -> Vec<Operand> {
        match op {
            TB::And | TB::Or => {
                let out = self.temp(ValTy::I32);
                let av = self.expr(a);
                self.emit(Inst::Set(out, Expr::Op(av[0].clone())));
                self.out.push(Vec::new());
                let bv = self.expr(b);
                self.emit(Inst::Set(out, Expr::Op(bv[0].clone())));
                let right = self.out.pop().expect("the branch");
                let (then, otherwise) = if op == TB::And {
                    (right, vec![])
                } else {
                    (vec![], right)
                };
                self.emit(Inst::If {
                    cond: Operand::Local(out),
                    then,
                    otherwise,
                });
                vec![Operand::Local(out)]
            }
            _ => {
                let av = self.expr(a);
                let bv = self.expr(b);
                if av.is_empty() || bv.is_empty() {
                    return vec![];
                }
                let cmp = |o| Some(o);
                let int_cmp = match op {
                    TB::Lt => cmp(BinOp::LtS),
                    TB::Le => cmp(BinOp::LeS),
                    TB::Gt => cmp(BinOp::GtS),
                    TB::Ge => cmp(BinOp::GeS),
                    TB::Eq => cmp(BinOp::Eq),
                    TB::Ne => cmp(BinOp::Ne),
                    _ => None,
                };
                match (op, a.ty) {
                    (TB::Add | TB::Sub | TB::Mul | TB::Div | TB::Rem, _) => {
                        vec![self.int_op(op, av[0].clone(), bv[0].clone(), at)]
                    }
                    (_, Ty::Str | Ty::Text) => {
                        let r = self.temp(ValTy::I32);
                        self.emit(Inst::Call {
                            callee: crate::Callee::Func(crate::runtime::STR_EQ.into()),
                            args: vec![av[0].clone(), av[1].clone(), bv[0].clone(), bv[1].clone()],
                            results: vec![r],
                        });
                        if op == TB::Ne {
                            vec![self.set(
                                ValTy::I32,
                                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(r)),
                            )]
                        } else {
                            vec![Operand::Local(r)]
                        }
                    }
                    (_, Ty::Bool) => vec![self.set(
                        ValTy::I32,
                        Expr::Bin(
                            int_cmp.expect("a comparison"),
                            ValTy::I32,
                            av[0].clone(),
                            bv[0].clone(),
                        ),
                    )],
                    _ => vec![self.set(
                        ValTy::I32,
                        Expr::Bin(
                            int_cmp.expect("a comparison"),
                            ValTy::I64,
                            av[0].clone(),
                            bv[0].clone(),
                        ),
                    )],
                }
            }
        }
    }
}

impl crate::Module {
    /// Take a lowered function, renumbering its data segments and fault sites into the
    /// module's, and recording its cost label.
    pub fn add_lowered(&mut self, lowered: &Lowered) -> u32 {
        let data: Vec<DataId> = lowered.data.iter().map(|d| self.data(d.clone())).collect();
        let sites: Vec<u32> = lowered.sites.iter().map(|p| self.site(*p)).collect();
        let mut f = lowered.function.clone();
        renumber(&mut f.body, &data, &sites);
        self.functions.push(f);
        self.label(lowered.label.0.clone(), lowered.label.1)
    }
}

fn renumber(body: &mut [Inst], data: &[DataId], sites: &[u32]) {
    let fix = |o: &mut Operand| {
        if let Operand::Data(d) = o {
            *d = data[d.0 as usize];
        }
    };
    let fix_expr = |e: &mut Expr| match e {
        Expr::Op(o) | Expr::Un(_, _, o) | Expr::MemoryGrow(o) => fix(o),
        Expr::Bin(_, _, a, b) => {
            fix(a);
            fix(b);
        }
        Expr::Load { addr, .. } => fix(addr),
        Expr::MemorySize => {}
    };
    for i in body {
        match i {
            Inst::Set(_, e) => fix_expr(e),
            Inst::SetGlobal(_, o) | Inst::BrIf(o, _) => fix(o),
            Inst::Store { addr, value, .. } => {
                fix(addr);
                fix(value);
            }
            Inst::Copy { dst, src, len } => {
                fix(dst);
                fix(src);
                fix(len);
            }
            Inst::Call { args, .. } | Inst::HostCall { args, .. } | Inst::Return(args) => {
                args.iter_mut().for_each(fix)
            }
            Inst::Block(b) | Inst::Loop(b) => renumber(b, data, sites),
            Inst::If {
                cond,
                then,
                otherwise,
            } => {
                fix(cond);
                renumber(then, data, sites);
                renumber(otherwise, data, sites);
            }
            Inst::Fault { site, subject, .. } => {
                *site = sites[*site as usize];
                if let Some(s) = subject {
                    fix(s);
                }
            }
            Inst::Br(_) | Inst::Trap | Inst::Pos(_) => {}
        }
    }
}
