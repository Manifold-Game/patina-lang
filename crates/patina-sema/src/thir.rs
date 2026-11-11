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
    Bool(bool),
    Str(String),
    Local(LocalId),
    /// A var of the handler's own component, by its index.
    Var(usize),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    /// A host binding called on a receiver: `by.tell("Hi")`.
    HostCall {
        binding: BindingId,
        receiver: Box<Expr>,
        args: Vec<Expr>,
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
    Return {
        range: TextRange,
    },
}

impl Stmt {
    pub fn range(&self) -> TextRange {
        match self {
            Stmt::Let { range, .. }
            | Stmt::Assign { range, .. }
            | Stmt::If { range, .. }
            | Stmt::Return { range } => *range,
            Stmt::Expr(e) => e.range,
        }
    }
}

/// A checked handler body.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypedBody {
    /// `Counter.use`.
    pub qualified: String,
    pub component: String,
    pub event: String,
    pub locals: Vec<Local>,
    /// The handler's parameters, in event order (locals too).
    pub params: Vec<LocalId>,
    pub stmts: Vec<Stmt>,
    /// The body's `{ … }` range.
    pub range: TextRange,
    /// The handler header's range (its `on` keyword to its parameters).
    pub header: TextRange,
}

impl TypedBody {
    pub fn local(&self, id: LocalId) -> &Local {
        &self.locals[id.0 as usize]
    }

    /// The same body with every range moved by `delta` bytes.
    pub fn shifted(&self, delta: i64) -> TypedBody {
        let s = |r: TextRange| {
            TextRange::new(
                (i64::from(r.start) + delta) as u32,
                (i64::from(r.end) + delta) as u32,
            )
        };
        fn expr(e: &Expr, s: &dyn Fn(TextRange) -> TextRange) -> Expr {
            let kind = match &e.kind {
                ExprKind::Binary(op, a, b) => {
                    ExprKind::Binary(*op, Box::new(expr(a, s)), Box::new(expr(b, s)))
                }
                ExprKind::Unary(op, a) => ExprKind::Unary(*op, Box::new(expr(a, s))),
                ExprKind::HostCall {
                    binding,
                    receiver,
                    args,
                } => ExprKind::HostCall {
                    binding: *binding,
                    receiver: Box::new(expr(receiver, s)),
                    args: args.iter().map(|a| expr(a, s)).collect(),
                },
                k => k.clone(),
            };
            Expr {
                kind,
                ty: e.ty,
                range: s(e.range),
            }
        }
        fn stmts(v: &[Stmt], s: &dyn Fn(TextRange) -> TextRange) -> Vec<Stmt> {
            v.iter()
                .map(|st| match st {
                    Stmt::Let { local, init, range } => Stmt::Let {
                        local: *local,
                        init: expr(init, s),
                        range: s(*range),
                    },
                    Stmt::Assign {
                        place,
                        op,
                        value,
                        range,
                    } => Stmt::Assign {
                        place: *place,
                        op: *op,
                        value: expr(value, s),
                        range: s(*range),
                    },
                    Stmt::If {
                        cond,
                        then,
                        otherwise,
                        range,
                    } => Stmt::If {
                        cond: expr(cond, s),
                        then: stmts(then, s),
                        otherwise: stmts(otherwise, s),
                        range: s(*range),
                    },
                    Stmt::Expr(e) => Stmt::Expr(expr(e, s)),
                    Stmt::Return { range } => Stmt::Return { range: s(*range) },
                })
                .collect()
        }
        TypedBody {
            locals: self
                .locals
                .iter()
                .map(|l| Local {
                    range: s(l.range),
                    ..l.clone()
                })
                .collect(),
            stmts: stmts(&self.stmts, &s),
            range: s(self.range),
            header: s(self.header),
            ..self.clone()
        }
    }
}
