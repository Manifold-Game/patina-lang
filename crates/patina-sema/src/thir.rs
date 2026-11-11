//! Typed bodies: the checker's output and lowering's only input. Every expression
//! carries its type, every name its definition and every call its target.

use patina_host::BindingId;
use patina_syntax::TextRange;

use crate::ty::Ty;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Local {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub range: TextRange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    /// Whole-number division, rounding down [B8].
    Div,
    /// The remainder, rounding down [B8].
    Rem,
    /// Exact division of floats.
    FDiv,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn parse(op: &str) -> Option<BinOp> {
        Some(match op {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "div" => BinOp::Div,
            "%" => BinOp::Rem,
            "/" => BinOp::FDiv,
            "==" => BinOp::Eq,
            "!=" => BinOp::Ne,
            "<" => BinOp::Lt,
            "<=" => BinOp::Le,
            ">" => BinOp::Gt,
            ">=" => BinOp::Ge,
            "&&" => BinOp::And,
            "||" => BinOp::Or,
            _ => return None,
        })
    }
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "div",
            BinOp::Rem => "%",
            BinOp::FDiv => "/",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
    pub range: TextRange,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExprKind {
    Int(i64),
    /// A float or a quantity in its canonical unit, as its bits.
    Float(u64),
    Bool(bool),
    Str(String),
    /// An asset by key: `base:brass_key`.
    Asset(String),
    /// A case of a prelude enum.
    EnumCase(u16, u16),
    Local(LocalId),
    /// A var of the body's own component, by its index.
    Var(usize),
    /// A setting of the body's own component, by its index.
    Setting(usize),
    /// The entity the component is on: `entity`.
    SelfEntity,
    /// A needed component (`hinge`), by its index in the mod: only a call's receiver.
    Need(u16),
    /// A player's body: a `Player` where an `Entity` is wanted.
    BodyOf(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    /// A host binding on a receiver: `by.tell("Hi")`, `player.inventory`.
    HostCall {
        binding: BindingId,
        receiver: Box<Expr>,
        args: Vec<Expr>,
        /// Why the host cannot run it, when it has no target: the call fails the run.
        missing: Option<String>,
    },
    /// A function of the mod on the same entity: the body's own component's, or a
    /// needed one's (`hinge.toggle()`).
    Call {
        component: u16,
        func: usize,
        qualified: String,
        args: Vec<Expr>,
    },
    /// `if c { … a } else { … b }` as a value.
    If {
        cond: Box<Expr>,
        then: Vec<Stmt>,
        then_value: Box<Expr>,
        otherwise: Vec<Stmt>,
        else_value: Box<Expr>,
    },
    /// Already reported.
    Error,
}

/// Something that can be assigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Local(LocalId),
    Var(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stmt {
    Let {
        local: LocalId,
        init: Expr,
        range: TextRange,
    },
    Assign {
        place: Place,
        /// `+=` is `Some(Add)`.
        op: Option<BinOp>,
        value: Expr,
        range: TextRange,
    },
    If {
        cond: Expr,
        then: Vec<Stmt>,
        otherwise: Vec<Stmt>,
        range: TextRange,
    },
    Expr(Expr),
    /// `emit opened`: an event of the body's own component, by its index.
    Emit {
        event: usize,
        range: TextRange,
    },
    Return {
        value: Option<Expr>,
        range: TextRange,
    },
}

impl Stmt {
    pub fn range(&self) -> TextRange {
        match self {
            Stmt::Let { range, .. }
            | Stmt::Assign { range, .. }
            | Stmt::If { range, .. }
            | Stmt::Emit { range, .. }
            | Stmt::Return { range, .. } => *range,
            Stmt::Expr(e) => e.range,
        }
    }
}

/// What a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BodyKind {
    /// A handler: run by an event.
    Handler,
    /// A function: called.
    Fn,
}

/// A checked handler or function body.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypedBody {
    /// `Counter.use`, `Hinge.toggle`.
    pub qualified: String,
    pub component: String,
    /// The component's index in the mod.
    pub component_index: u16,
    pub kind: BodyKind,
    /// The handler's event (empty for a function).
    pub event: String,
    pub locals: Vec<Local>,
    /// The parameters, in order (locals too).
    pub params: Vec<LocalId>,
    /// What a function gives back.
    pub ret: Ty,
    pub stmts: Vec<Stmt>,
    /// The body's `{ … }` range.
    pub range: TextRange,
    /// The header's range (its first keyword to its parameters).
    pub header: TextRange,
}

fn map_expr(e: &mut Expr, f: &dyn Fn(TextRange) -> TextRange) {
    e.range = f(e.range);
    match &mut e.kind {
        ExprKind::Binary(_, a, b) => {
            map_expr(a, f);
            map_expr(b, f);
        }
        ExprKind::Unary(_, a) | ExprKind::BodyOf(a) => map_expr(a, f),
        ExprKind::HostCall { receiver, args, .. } => {
            map_expr(receiver, f);
            args.iter_mut().for_each(|a| map_expr(a, f));
        }
        ExprKind::Call { args, .. } => args.iter_mut().for_each(|a| map_expr(a, f)),
        ExprKind::If {
            cond,
            then,
            then_value,
            otherwise,
            else_value,
        } => {
            map_expr(cond, f);
            map_stmts(then, f);
            map_expr(then_value, f);
            map_stmts(otherwise, f);
            map_expr(else_value, f);
        }
        _ => {}
    }
}

fn map_stmts(v: &mut [Stmt], f: &dyn Fn(TextRange) -> TextRange) {
    for st in v {
        match st {
            Stmt::Let { init, range, .. } => {
                map_expr(init, f);
                *range = f(*range);
            }
            Stmt::Assign { value, range, .. } => {
                map_expr(value, f);
                *range = f(*range);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                range,
            } => {
                map_expr(cond, f);
                map_stmts(then, f);
                map_stmts(otherwise, f);
                *range = f(*range);
            }
            Stmt::Expr(e) => map_expr(e, f),
            Stmt::Emit { range, .. } => *range = f(*range),
            Stmt::Return { value, range } => {
                if let Some(v) = value {
                    map_expr(v, f);
                }
                *range = f(*range);
            }
        }
    }
}

impl TypedBody {
    pub fn local(&self, id: LocalId) -> &Local {
        &self.locals[id.0 as usize]
    }

    /// The same body with every range moved by `delta` bytes.
    pub fn shifted(&self, delta: i64) -> TypedBody {
        let s = move |r: TextRange| {
            TextRange::new(
                (i64::from(r.start) + delta) as u32,
                (i64::from(r.end) + delta) as u32,
            )
        };
        let mut out = self.clone();
        for l in &mut out.locals {
            l.range = s(l.range);
        }
        map_stmts(&mut out.stmts, &s);
        out.range = s(out.range);
        out.header = s(out.header);
        out
    }
}
