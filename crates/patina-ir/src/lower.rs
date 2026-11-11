//! Lowering a typed body to PIR.
//!
//! A handler or function becomes one function: `Counter.use(ctx, self_handle, self_id,
//! params…)`. `ctx` points at the run's frame table: one `i32` per component of the mod,
//! the address of that component's state frame ([`crate::frame`]) on the run's entity,
//! filled by the host backend for the components the run can reach. `self_handle` and
//! `self_id` are the entity the run is about; the values follow, flattened. A call to a
//! function of the mod (`hinge.toggle()`) passes the same table and entity, so sibling
//! components share one run. Statements start with a [`Inst::Pos`], so the line table
//! has a row for each. Integer arithmetic that overflows faults (decisions, "Types and
//! values": the run fails, the same way in dev and release); `div` and `%` round down
//! [B8] and fault on a zero divisor, saying so before they trap. Floats and quantities
//! are `f64`s in their canonical unit.
//!
//! Data segments and fault sites are numbered within the function; the module that
//! takes the function renumbers them ([`Lowered`]), so a function lowered once is
//! reused in any module.

use patina_sema::thir::{BinOp as TB, Expr as TE, ExprKind as TK, Place, Stmt, UnOp as TU};
use patina_sema::{Repr, Ty, TypedBody};
use patina_syntax::{LineIndex, TextRange};

use crate::frame::{FrameLayout, Slot, Stored, stored};
use crate::{
    BinOp, Callee, DataId, Expr, Function, Inst, Local, MemTy, Operand, SrcPos, UnOp, ValTy,
};

/// A lowered function with its own data segments and fault sites.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lowered {
    pub function: Function,
    /// Data segments, by the `DataId`s the function uses.
    pub data: Vec<Vec<u8>>,
    /// Fault sites, by the site numbers the function uses.
    pub sites: Vec<SrcPos>,
    /// The body's cost label: its name and where it is declared.
    pub label: (String, SrcPos),
}

/// The machine values a language type is flattened into.
pub fn flat(ty: Ty) -> Vec<ValTy> {
    match ty {
        Ty::Int => vec![ValTy::I64],
        Ty::Float | Ty::Angle | Ty::Time => vec![ValTy::F64],
        Ty::Bool | Ty::Enum(_) => vec![ValTy::I32],
        Ty::Str | Ty::Text => vec![ValTy::I32, ValTy::I32],
        Ty::Entity => vec![ValTy::I64, ValTy::I64],
        // peer, durable id high and low, and its body's handle and durable id.
        Ty::Player => vec![ValTy::I64; 5],
        Ty::Host(h) => match h.repr {
            Repr::Asset => vec![ValTy::I32, ValTy::I32],
            Repr::Entity => vec![ValTy::I64, ValTy::I64],
            Repr::EntityName => vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
        },
        Ty::Component(_) | Ty::Unit | Ty::Error => vec![],
    }
}

/// The parameters every handler and function takes before its own: the frame table,
/// the entity's handle and its durable id.
pub const HANDLER_PREFIX: [ValTy; 3] = [ValTy::I32, ValTy::I64, ValTy::I64];

/// The frame table's slot for component `index`.
pub fn ctx_offset(index: u16) -> u32 {
    u32::from(index) * 4
}

/// Lower a body of the component whose frame is `layout`.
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
    let mut f = Function::new(body.qualified.clone(), params, flat(body.ret));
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
    // The component's own frame, from the run's table.
    let frame = f.local(ValTy::I32);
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
        frame,
    };
    lw.emit(Inst::Set(
        frame,
        Expr::Load {
            ty: MemTy::I32,
            addr: Operand::Local(CTX),
            offset: ctx_offset(body.component_index),
        },
    ));
    for s in &body.stmts {
        lw.stmt(s);
    }
    if !body.ret.eq(&Ty::Unit) && !body.ret.is_error() {
        // The checker makes a function that gives a value end with `return`.
        lw.emit(Inst::Trap);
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
    /// The component's frame.
    frame: Local,
}

const CTX: Local = Local(0);
const SELF_HANDLE: Local = Local(1);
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
            // No handler in the mod hears this component's own events yet, so an
            // event goes nowhere (an engine gap: events other mods and the wiring
            // panel hear, slice-2 report).
            Stmt::Emit { .. } => {}
            Stmt::Return { value, .. } => {
                let vals = match value {
                    Some(v) => self.expr(v),
                    None => vec![],
                };
                self.emit(Inst::Return(vals));
            }
        }
    }

    fn read_place(&mut self, place: Place) -> Vec<Operand> {
        match place {
            Place::Local(id) => self.slots[id.0 as usize]
                .iter()
                .map(|l| Operand::Local(*l))
                .collect(),
            Place::Var(i) => self.load_slot(self.layout.var(i)),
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
                let slot = self.layout.var(i);
                let frame = Operand::Local(self.frame);
                match stored(slot.ty) {
                    Stored::I64 => self.emit(Inst::Store {
                        ty: MemTy::I64,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::F64 => self.emit(Inst::Store {
                        ty: MemTy::F64,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::I32 => self.emit(Inst::Store {
                        ty: MemTy::I32,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::Bytes => {
                        for (k, v) in vals.into_iter().enumerate() {
                            self.emit(Inst::Store {
                                ty: MemTy::I32,
                                addr: frame.clone(),
                                offset: slot.offset + 4 * k as u32,
                                value: v,
                            });
                        }
                    }
                }
            }
        }
    }

    /// A var's or setting's value from the frame.
    fn load_slot(&mut self, slot: Slot) -> Vec<Operand> {
        let frame = Operand::Local(self.frame);
        let load = |ty, offset| Expr::Load {
            ty,
            addr: frame.clone(),
            offset,
        };
        let stored_vals = match stored(slot.ty) {
            Stored::I64 => vec![self.set(ValTy::I64, load(MemTy::I64, slot.offset))],
            Stored::F64 => vec![self.set(ValTy::F64, load(MemTy::F64, slot.offset))],
            Stored::I32 => vec![self.set(ValTy::I32, load(MemTy::I32, slot.offset))],
            Stored::Bytes => vec![
                self.set(ValTy::I32, load(MemTy::I32, slot.offset)),
                self.set(ValTy::I32, load(MemTy::I32, slot.offset + 4)),
            ],
        };
        // A part is kept by its name; its value is the entity's part.
        match slot.ty {
            Ty::Host(h) if h.repr == Repr::EntityName => {
                let mut v = vec![Operand::Local(SELF_HANDLE), Operand::Local(SELF_ID)];
                v.extend(stored_vals);
                v
            }
            _ => stored_vals,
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
            TK::Float(b) => vec![Operand::F64(*b)],
            TK::Bool(b) => vec![Operand::I32(i32::from(*b))],
            TK::Str(s) | TK::Asset(s) => {
                let len = s.len() as i32;
                let d = self.data(s.as_bytes().to_vec());
                vec![Operand::Data(d), Operand::I32(len)]
            }
            TK::EnumCase(_, case) => vec![Operand::I32(i32::from(*case))],
            TK::Local(id) => self.slots[id.0 as usize]
                .iter()
                .map(|l| Operand::Local(*l))
                .collect(),
            TK::Var(i) => self.load_slot(self.layout.var(*i)),
            TK::Setting(i) => self.load_slot(self.layout.setting(*i)),
            TK::SelfEntity => vec![Operand::Local(SELF_HANDLE), Operand::Local(SELF_ID)],
            TK::Need(_) => vec![],
            TK::Unary(op, x) => {
                let v = self.expr(x);
                match op {
                    TU::Neg if x.ty.is_floating() => {
                        vec![self.set(ValTy::F64, Expr::Un(UnOp::FNeg, ValTy::F64, v[0].clone()))]
                    }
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
            TK::BodyOf(p) => {
                // A player is its peer, durable id and body: the body is the last two.
                let v = self.expr(p);
                v[v.len().saturating_sub(2)..].to_vec()
            }
            TK::HostCall {
                missing: Some(reason),
                ..
            } => {
                self.fault_if(Operand::I32(1), reason.clone(), e.range);
                flat(e.ty)
                    .into_iter()
                    .map(|t| match t {
                        ValTy::I32 => Operand::I32(0),
                        ValTy::I64 => Operand::I64(0),
                        ValTy::F64 => Operand::F64(0),
                        ValTy::F32 => Operand::F32(0),
                    })
                    .collect()
            }
            TK::HostCall {
                binding,
                receiver,
                args,
                missing: None,
            } => {
                let mut flat_args = self.expr(receiver);
                for a in args {
                    flat_args.extend(self.expr(a));
                }
                let results: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                // The run's entity, for a binding that needs to know it (a fault's
                // subject, a sound's source).
                self.emit(Inst::HostCall {
                    binding: *binding,
                    args: flat_args,
                    results: results.clone(),
                });
                results.into_iter().map(Operand::Local).collect()
            }
            TK::Call {
                qualified, args, ..
            } => {
                let mut flat_args = vec![
                    Operand::Local(CTX),
                    Operand::Local(SELF_HANDLE),
                    Operand::Local(SELF_ID),
                ];
                for a in args {
                    flat_args.extend(self.expr(a));
                }
                let results: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                self.emit(Inst::Call {
                    callee: Callee::Func(qualified.clone()),
                    args: flat_args,
                    results: results.clone(),
                });
                results.into_iter().map(Operand::Local).collect()
            }
            TK::If {
                cond,
                then,
                then_value,
                otherwise,
                else_value,
            } => {
                let c = self.expr(cond);
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                self.out.push(Vec::new());
                for s in then {
                    self.stmt(s);
                }
                let v = self.expr(then_value);
                for (o, x) in outs.iter().zip(v) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                let then_code = self.out.pop().expect("the branch");
                self.out.push(Vec::new());
                for s in otherwise {
                    self.stmt(s);
                }
                let v = self.expr(else_value);
                for (o, x) in outs.iter().zip(v) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                let else_code = self.out.pop().expect("the branch");
                self.emit(Inst::If {
                    cond: c[0].clone(),
                    then: then_code,
                    otherwise: else_code,
                });
                outs.into_iter().map(Operand::Local).collect()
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
                let cmp = match op {
                    TB::Lt => Some(BinOp::LtS),
                    TB::Le => Some(BinOp::LeS),
                    TB::Gt => Some(BinOp::GtS),
                    TB::Ge => Some(BinOp::GeS),
                    TB::Eq => Some(BinOp::Eq),
                    TB::Ne => Some(BinOp::Ne),
                    _ => None,
                };
                if a.ty.is_floating() || b.ty.is_floating() {
                    // Floats and quantities: no overflow to check (they go to infinity).
                    let o = cmp.unwrap_or(match op {
                        TB::Add => BinOp::Add,
                        TB::Sub => BinOp::Sub,
                        TB::Mul => BinOp::Mul,
                        _ => BinOp::DivS,
                    });
                    let ty = if cmp.is_some() {
                        ValTy::I32
                    } else {
                        ValTy::F64
                    };
                    return vec![
                        self.set(ty, Expr::Bin(o, ValTy::F64, av[0].clone(), bv[0].clone())),
                    ];
                }
                match (op, a.ty) {
                    (TB::Add | TB::Sub | TB::Mul | TB::Div | TB::Rem, _) => {
                        vec![self.int_op(op, av[0].clone(), bv[0].clone(), at)]
                    }
                    (_, Ty::Str | Ty::Text) => {
                        let r = self.temp(ValTy::I32);
                        self.emit(Inst::Call {
                            callee: Callee::Func(crate::runtime::STR_EQ.into()),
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
                    (_, Ty::Bool | Ty::Enum(_)) => vec![self.set(
                        ValTy::I32,
                        Expr::Bin(
                            cmp.expect("a comparison"),
                            ValTy::I32,
                            av[0].clone(),
                            bv[0].clone(),
                        ),
                    )],
                    _ => vec![self.set(
                        ValTy::I32,
                        Expr::Bin(
                            cmp.expect("a comparison"),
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
