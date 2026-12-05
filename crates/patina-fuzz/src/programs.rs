//! Well-typed programs, and what they must give.
//!
//! [`program`] writes a mod of one component whose `go()` computes with ints,
//! floats, bools, quantities (time, distance, speed), lists, maps, optionals, a
//! struct and an enum, through `let` and `var`, `if`, `match`, `for` over ranges,
//! lists and maps, `while` with `break` and `continue`, closures, the maths
//! functions, functions of its own and functions that `fail` (handled with `??`,
//! `match` and `try`, their work undone), and leaves its answers in the component's
//! vars. [`Program::expected`] is the oracle: the same program evaluated in Rust as
//! the language reference says (docs/reference/expressions.md, statements.md,
//! types.md), the maths by `libm`, the engine's deterministic maths.
//!
//! Everything a program does is decided by the reference, so the oracle can say it:
//! where the reference leaves an order open (whether `m[k, or: d]` works `d` out when
//! `k` is there, how often `sort_by` calls its key), the generator writes only code
//! that can't tell.

use std::fmt::Write as _;

use crate::rng::Rng;

/// The types a program's values have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    /// Seconds.
    Time,
    /// Metres.
    Dist,
    /// Metres a second.
    Speed,
    /// `[int]`
    List,
    /// `[int: int]`
    Map,
    /// `int?`
    Opt,
    /// `Pt`: `struct Pt { a: int, b: float }`
    Pt,
    /// `Kind`: `enum Kind { p, q, r }`
    Kind,
}

impl Ty {
    fn written(self) -> &'static str {
        match self {
            Ty::Int => "int",
            Ty::Float => "float",
            Ty::Bool => "bool",
            Ty::Time => "time",
            Ty::Dist => "distance",
            Ty::Speed => "speed",
            Ty::List => "[int]",
            Ty::Map => "[int: int]",
            Ty::Opt => "int?",
            Ty::Pt => "Pt",
            Ty::Kind => "Kind",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    /// `/`: exact division, a float (or a quantity).
    FDiv,
    /// `div`
    Div,
    /// `%`
    Rem,
}

impl Op {
    fn symbol(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::FDiv => "/",
            Op::Div => "div",
            Op::Rem => "%",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    fn symbol(self) -> &'static str {
        match self {
            Cmp::Eq => "==",
            Cmp::Ne => "!=",
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
        }
    }
    const ALL: [Cmp; 6] = [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::Gt, Cmp::Ge];
}

/// An expression; each knows its type from where the generator put it.
#[derive(Clone, Debug)]
pub enum E {
    Int(i64),
    /// A float literal as written, and its value.
    Float(String, f64),
    Bool(bool),
    /// A quantity literal as written (`1.5min`), its value in the base unit.
    Qty(String, f64),
    Local(String),
    /// A binary operation: its operands' types decide what it is.
    Bin(Op, Box<E>, Ty, Box<E>, Ty),
    Neg(Box<E>, Ty),
    Not(Box<E>),
    Cmp(Cmp, Box<E>, Box<E>, Ty),
    And(Box<E>, Box<E>),
    Or(Box<E>, Box<E>),
    /// `x in lo..hi`
    InRange(Box<E>, i64, i64),
    If(Box<E>, Box<E>, Box<E>),
    /// `match k { .p => a  .q => b  .r => c }`
    Match(Box<E>, Box<[E; 3]>),
    /// `min(a, b)` or `max(a, b)` (the bool says max) of one type.
    MinMax(bool, Box<E>, Box<E>, Ty),
    /// `round(x)`, `floor(x)`, `ceil(x)`: 0, 1, 2.
    Whole(u8, Box<E>),
    /// A maths function of plain floats: `sqrt`, `exp`, `ln`, `pow`, and `sin`, `cos`,
    /// `tan` of `x * 1rad`, `asin`, `acos`, `atan`, `atan2` divided by `1rad`.
    Maths(&'static str, Vec<E>),
    /// A function of the component's, by its index: `h0(a, b: c)`.
    Call(usize, Vec<E>),
    /// A failing function's call with `?? d`.
    FailOr(usize, Vec<E>, Box<E>),
    /// `match f(args) { v: int => ok  .bad => a  .worse => b }`; `ok` may read `v`.
    FailMatch(usize, Vec<E>, String, Box<E>, Box<E>, Box<E>),
    /// `try f(args)`, in a failing function.
    Try(usize, Vec<E>),
    /// `xs[i] ?? d`
    IndexOr(String, Box<E>, Box<E>),
    /// `xs.first ?? d` / `xs.last ?? d`
    EndOr(String, bool, Box<E>),
    Count(String),
    /// `xs.contains(x)`
    Contains(String, Box<E>),
    /// `xs.any(x => b)`
    Any(String, String, Box<E>),
    /// `xs.filter(x => b).count`
    FilterCount(String, String, Box<E>),
    /// `xs.max_by(x => k) ?? d` (the bool says max)
    ByOr(String, bool, String, Box<E>, Box<E>),
    /// `[a, b, c]`
    ListLit(Vec<E>),
    /// `xs.map(x => e)`, `xs.filter(x => b)`, `xs.sort_by(x => k)`: 0, 1, 2.
    ListFn(u8, String, String, Box<E>),
    /// `m[k] ?? d`
    MapOr(String, Box<E>, Box<E>),
    /// `m[k, or: d]`, `d` a literal.
    MapOrLit(String, Box<E>, i64),
    MapCount(String),
    MapContains(String, Box<E>),
    /// `[k: v, …]`, keys distinct.
    MapLit(Vec<(i64, E)>),
    /// `o ?? d`, `o` an optional.
    OptOr(Box<E>, Box<E>),
    /// `xs[i]`, an `int?`
    IndexOpt(String, Box<E>),
    /// `m[k]`, an `int?`
    MapOpt(String, Box<E>),
    /// `none`, where the type is written.
    NoneLit,
    /// `Pt(a: x, b: y)`
    PtLit(Box<E>, Box<E>),
    /// `p.a` (int) or `p.b` (float)
    Field(String, bool),
    /// `p == q`, two struct values.
    PtEq(Box<E>, Box<E>),
    /// `xs == ys`
    ListEq(Box<E>, Box<E>),
    /// `Kind.p`
    KindLit(u8),
}

/// A statement.
#[derive(Clone, Debug)]
pub enum S {
    /// `let`/`var name[: T] = e`
    Let(String, Ty, E, bool),
    /// `name op= e` (op `None` for `=`)
    Assign(String, Option<Op>, E),
    If(E, Vec<S>, Vec<S>),
    /// `for name in lo..hi { }`
    ForRange(String, i64, i64, Vec<S>),
    ForList(String, String, Vec<S>),
    ForMap(String, String, String, Vec<S>),
    /// `var c = 0` then `while c < n { c += 1 … }`
    While(String, i64, Vec<S>),
    Break,
    Continue,
    /// `xs.add(e)`
    Add(String, E),
    /// `xs.insert(e, at: i)`
    Insert(String, E, E),
    /// `if let r = xs.remove(at: i) { acc += r }`, `acc` an int var.
    RemoveInto(String, E, String),
    /// `xs[i] = e` / `xs[i] += e`
    SetItem(String, E, bool, E),
    /// `m[k] = e`
    MapSet(String, E, E),
    /// `m[k, or: 0] += e`
    MapBump(String, E, E),
    /// `if let r = m.remove(k) { acc += r }`
    MapRemoveInto(String, E, String),
    /// `if let v = o { … } else { … }`
    IfLet(String, String, Vec<S>, Vec<S>),
    MatchKind(E, Box<[Vec<S>; 3]>),
    /// `if c { fail .bad }` / `.worse`
    FailIf(E, bool),
    /// `return`, in `go`
    Return,
}

/// A function of the component: `fn h0(a: int, b: float) -> int`, maybe `fails
/// Oops`, its body, and what it returns.
#[derive(Clone, Debug)]
pub struct Func {
    pub params: Vec<(String, Ty)>,
    pub fails: bool,
    pub body: Vec<S>,
    pub ret: E,
}

/// A component var the answers are left in.
#[derive(Clone, Debug)]
pub struct Out {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub outs: Vec<Out>,
    pub funcs: Vec<Func>,
    pub go: Vec<S>,
}

// ---- writing ----------------------------------------------------------------------

fn closure(p: &str, body: &E) -> String {
    format!("{p} => {}", ex(body))
}

fn args(f: &Func, a: &[E]) -> String {
    let mut s = String::new();
    for (i, (e, (name, _))) in a.iter().zip(&f.params).enumerate() {
        if i > 0 {
            let _ = write!(s, ", {name}: ");
        }
        s += &ex(e);
    }
    s
}

thread_local! {
    static FUNCS: std::cell::RefCell<Vec<Func>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn call(i: usize, a: &[E]) -> String {
    FUNCS.with(|f| format!("f{i}({})", args(&f.borrow()[i], a)))
}

/// An expression as Patina, in parentheses wherever precedence could matter.
pub fn ex(e: &E) -> String {
    match e {
        E::Int(n) if *n < 0 => format!("({n})"),
        E::Int(n) => n.to_string(),
        E::Float(s, _) | E::Qty(s, _) => s.clone(),
        E::Bool(b) => b.to_string(),
        E::Local(n) => n.clone(),
        E::Bin(op, a, _, b, _) => format!("({} {} {})", ex(a), op.symbol(), ex(b)),
        E::Neg(a, _) => format!("(-{})", ex(a)),
        E::Not(a) => format!("(!{})", ex(a)),
        E::Cmp(c, a, b, _) => format!("({} {} {})", ex(a), c.symbol(), ex(b)),
        E::And(a, b) => format!("({} && {})", ex(a), ex(b)),
        E::Or(a, b) => format!("({} || {})", ex(a), ex(b)),
        E::InRange(x, lo, hi) => {
            format!("({} in {}..{})", ex(x), ex(&E::Int(*lo)), ex(&E::Int(*hi)))
        }
        E::If(c, a, b) => format!("(if {} {{ {} }} else {{ {} }})", ex(c), ex(a), ex(b)),
        E::Match(k, arms) => format!(
            "(match {} {{ .p => {}\n .q => {}\n .r => {} }})",
            ex(k),
            ex(&arms[0]),
            ex(&arms[1]),
            ex(&arms[2])
        ),
        E::MinMax(max, a, b, _) => {
            format!("{}({}, {})", if *max { "max" } else { "min" }, ex(a), ex(b))
        }
        E::Whole(k, x) => format!("{}({})", ["round", "floor", "ceil"][*k as usize], ex(x)),
        E::Maths(f, a) => match *f {
            "sin" | "cos" | "tan" => format!("{f}({} * 1rad)", ex(&a[0])),
            "asin" | "acos" | "atan" => format!("({f}({}) / 1rad)", ex(&a[0])),
            "atan2" => format!("(atan2({}, {}) / 1rad)", ex(&a[0]), ex(&a[1])),
            _ => format!("{f}({})", a.iter().map(ex).collect::<Vec<_>>().join(", ")),
        },
        E::Call(i, a) => call(*i, a),
        E::FailOr(i, a, d) => format!("({} ?? {})", call(*i, a), ex(d)),
        E::FailMatch(i, a, v, ok, bad, worse) => format!(
            "(match {} {{ {v}: int => {}\n .bad => {}\n .worse => {} }})",
            call(*i, a),
            ex(ok),
            ex(bad),
            ex(worse)
        ),
        E::Try(i, a) => format!("(try {})", call(*i, a)),
        E::IndexOr(xs, i, d) => format!("({xs}[{}] ?? {})", ex(i), ex(d)),
        E::EndOr(xs, last, d) => {
            format!(
                "({xs}.{} ?? {})",
                if *last { "last" } else { "first" },
                ex(d)
            )
        }
        E::Count(xs) => format!("{xs}.count"),
        E::Contains(xs, x) => format!("{xs}.contains({})", ex(x)),
        E::Any(xs, p, b) => format!("{xs}.any({})", closure(p, b)),
        E::FilterCount(xs, p, b) => format!("{xs}.filter({}).count", closure(p, b)),
        E::ByOr(xs, max, p, k, d) => format!(
            "({xs}.{}({}) ?? {})",
            if *max { "max_by" } else { "min_by" },
            closure(p, k),
            ex(d)
        ),
        E::ListLit(items) => format!("[{}]", items.iter().map(ex).collect::<Vec<_>>().join(", ")),
        E::ListFn(k, xs, p, b) => format!(
            "{xs}.{}({})",
            ["map", "filter", "sort_by"][*k as usize],
            closure(p, b)
        ),
        E::MapOr(m, k, d) => format!("({m}[{}] ?? {})", ex(k), ex(d)),
        E::MapOrLit(m, k, d) => format!("{m}[{}, or: {}]", ex(k), ex(&E::Int(*d))),
        E::MapCount(m) => format!("{m}.count"),
        E::MapContains(m, k) => format!("{m}.contains({})", ex(k)),
        E::MapLit(entries) if entries.is_empty() => "[:]".into(),
        E::MapLit(entries) => format!(
            "[{}]",
            entries
                .iter()
                .map(|(k, v)| format!("{}: {}", ex(&E::Int(*k)), ex(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        E::OptOr(o, d) => format!("({} ?? {})", ex(o), ex(d)),
        E::IndexOpt(xs, i) => format!("{xs}[{}]", ex(i)),
        E::MapOpt(m, k) => format!("{m}[{}]", ex(k)),
        E::NoneLit => "none".into(),
        E::PtLit(a, b) => format!("Pt(a: {}, b: {})", ex(a), ex(b)),
        E::Field(p, a) => format!("{p}.{}", if *a { "a" } else { "b" }),
        E::PtEq(a, b) | E::ListEq(a, b) => format!("({} == {})", ex(a), ex(b)),
        E::KindLit(k) => format!("Kind.{}", ["p", "q", "r"][*k as usize]),
    }
}

fn block(out: &mut String, body: &[S], depth: usize) {
    for s in body {
        stmt(out, s, depth);
    }
}

fn stmt(out: &mut String, s: &S, d: usize) {
    let pad = "    ".repeat(d);
    let inner = |out: &mut String, body: &[S]| block(out, body, d + 1);
    match s {
        S::Let(n, ty, e, var) => {
            let kw = if *var { "var" } else { "let" };
            let _ = writeln!(out, "{pad}{kw} {n}: {} = {}", ty.written(), ex(e));
        }
        S::Assign(n, op, e) => {
            let op = op.map_or(String::new(), |o| o.symbol().to_string());
            let _ = writeln!(out, "{pad}{n} {op}= {}", ex(e));
        }
        S::If(c, a, b) => {
            let _ = writeln!(out, "{pad}if {} {{", ex(c));
            inner(out, a);
            if b.is_empty() {
                let _ = writeln!(out, "{pad}}}");
            } else {
                let _ = writeln!(out, "{pad}}} else {{");
                inner(out, b);
                let _ = writeln!(out, "{pad}}}");
            }
        }
        S::ForRange(n, lo, hi, body) => {
            let _ = writeln!(
                out,
                "{pad}for {n} in {}..{} {{",
                ex(&E::Int(*lo)),
                ex(&E::Int(*hi))
            );
            inner(out, body);
            let _ = writeln!(out, "{pad}}}");
        }
        S::ForList(n, xs, body) => {
            let _ = writeln!(out, "{pad}for {n} in {xs} {{");
            inner(out, body);
            let _ = writeln!(out, "{pad}}}");
        }
        S::ForMap(k, v, m, body) => {
            let _ = writeln!(out, "{pad}for {k}, {v} in {m} {{");
            inner(out, body);
            let _ = writeln!(out, "{pad}}}");
        }
        S::While(c, n, body) => {
            let _ = writeln!(out, "{pad}var {c} = 0");
            let _ = writeln!(out, "{pad}while {c} < {n} {{");
            let _ = writeln!(out, "{pad}    {c} += 1");
            inner(out, body);
            let _ = writeln!(out, "{pad}}}");
        }
        S::Break => {
            let _ = writeln!(out, "{pad}break");
        }
        S::Continue => {
            let _ = writeln!(out, "{pad}continue");
        }
        S::Add(xs, e) => {
            let _ = writeln!(out, "{pad}{xs}.add({})", ex(e));
        }
        S::Insert(xs, e, i) => {
            let _ = writeln!(out, "{pad}{xs}.insert({}, at: {})", ex(e), ex(i));
        }
        S::RemoveInto(xs, i, acc) => {
            let _ = writeln!(
                out,
                "{pad}if let r = {xs}.remove(at: {}) {{ {acc} += r }}",
                ex(i)
            );
        }
        S::SetItem(xs, i, plus, e) => {
            let op = if *plus { "+=" } else { "=" };
            let _ = writeln!(out, "{pad}{xs}[{}] {op} {}", ex(i), ex(e));
        }
        S::MapSet(m, k, e) => {
            let _ = writeln!(out, "{pad}{m}[{}] = {}", ex(k), ex(e));
        }
        S::MapBump(m, k, e) => {
            let _ = writeln!(out, "{pad}{m}[{}, or: 0] += {}", ex(k), ex(e));
        }
        S::MapRemoveInto(m, k, acc) => {
            let _ = writeln!(
                out,
                "{pad}if let r = {m}.remove({}) {{ {acc} += r }}",
                ex(k)
            );
        }
        S::IfLet(v, o, a, b) => {
            let _ = writeln!(out, "{pad}if let {v} = {o} {{");
            inner(out, a);
            let _ = writeln!(out, "{pad}}} else {{");
            inner(out, b);
            let _ = writeln!(out, "{pad}}}");
        }
        S::MatchKind(k, arms) => {
            let _ = writeln!(out, "{pad}match {} {{", ex(k));
            for (case, body) in ["p", "q", "r"].iter().zip(arms.iter()) {
                let _ = writeln!(out, "{pad}    .{case} => {{");
                block(out, body, d + 2);
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        S::FailIf(c, worse) => {
            let case = if *worse { "worse" } else { "bad" };
            let _ = writeln!(out, "{pad}if {} {{ fail .{case} }}", ex(c));
        }
        S::Return => {
            let _ = writeln!(out, "{pad}return");
        }
    }
}

/// The component's name.
pub const COMPONENT: &str = "L";

impl Program {
    /// The program as a Patina script.
    pub fn source(&self) -> String {
        FUNCS.with(|f| *f.borrow_mut() = self.funcs.clone());
        let mut out = String::new();
        out += "enum Kind { p, q, r }\n\nenum Oops { bad, worse }\n\nstruct Pt {\n    a: int\n    b: float\n}\n\n";
        let _ = writeln!(out, "component {COMPONENT} {{");
        for o in &self.outs {
            let zero = match o.ty {
                Ty::Int => "0",
                Ty::Float => "0.0",
                Ty::Bool => "false",
                Ty::Time => "0s",
                Ty::Dist => "0m",
                Ty::Speed => "0m/s",
                _ => unreachable!("an answer is a number or a bool"),
            };
            let _ = writeln!(out, "    var {}: {} = {zero}", o.name, o.ty.written());
        }
        for (i, f) in self.funcs.iter().enumerate() {
            let params: Vec<String> = f
                .params
                .iter()
                .map(|(n, t)| format!("{n}: {}", t.written()))
                .collect();
            let fails = if f.fails { " fails Oops" } else { "" };
            let _ = writeln!(out, "\n    fn f{i}({}) -> int{fails} {{", params.join(", "));
            block(&mut out, &f.body, 2);
            let _ = writeln!(out, "        return {}", ex(&f.ret));
            let _ = writeln!(out, "    }}");
        }
        let _ = writeln!(out, "\n    pub fn go() {{");
        block(&mut out, &self.go, 2);
        let _ = writeln!(out, "    }}\n}}");
        out
    }
}

// ---- generating -------------------------------------------------------------------

/// A name in scope: its type, and whether it may be assigned.
#[derive(Clone, Debug)]
struct Name {
    name: String,
    ty: Ty,
    mutable: bool,
}

struct Gen<'r> {
    rng: &'r mut Rng,
    scopes: Vec<Vec<Name>>,
    next: usize,
    funcs: Vec<Func>,
    outs: Vec<Out>,
    /// Inside a loop: `break` and `continue` may stand.
    in_loop: usize,
    /// Generating function `Some(i)`'s body; `None` for `go`.
    func: Option<usize>,
    /// A closure's parameter is in scope: nothing but a pure value may be written
    /// (no calls of the component's functions).
    in_closure: bool,
    /// The function being generated fails (`try` may stand in it).
    fails_now: bool,
    /// Statements still to write: a bound on the program's size.
    budget: usize,
}

const FLOATS: &[&str] = &[
    "0.0",
    "0.5",
    "1.0",
    "1.5",
    "2.25",
    "3.125",
    "10.0",
    "0.1",
    "0.3",
    "100.5",
    "1000000.0",
    "123.456",
    "2.0",
    "7.75",
    "0.001",
    "4503599627370497.0",
];
const BIG: &[i64] = &[
    i64::MAX,
    i64::MAX - 1,
    -i64::MAX,
    4_611_686_018_427_387_904,
    3_037_000_499,
    3_037_000_500,
    4_294_967_296,
    1_000_000_007,
    65_536,
];

impl Gen<'_> {
    fn fresh(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    fn names(&self, ty: Ty) -> Vec<Name> {
        let mut out: Vec<Name> = self
            .scopes
            .iter()
            .flatten()
            .filter(|n| n.ty == ty)
            .cloned()
            .collect();
        // The component's vars are names too.
        out.extend(self.outs.iter().filter(|o| o.ty == ty).map(|o| Name {
            name: o.name.clone(),
            ty,
            mutable: (self.func.is_none() || self.fails_now) && !self.in_closure,
        }));
        out
    }

    fn mutable(&self, ty: Ty) -> Vec<String> {
        self.names(ty)
            .into_iter()
            .filter(|n| n.mutable)
            .map(|n| n.name)
            .collect()
    }

    fn declare(&mut self, name: &str, ty: Ty, mutable: bool) {
        self.scopes.last_mut().expect("a scope").push(Name {
            name: name.to_string(),
            ty,
            mutable,
        });
    }

    fn small(&mut self) -> i64 {
        self.rng.range(-3, 12)
    }

    fn int_lit(&mut self) -> i64 {
        match self.rng.below(12) {
            0 => *self.rng.pick(BIG),
            1 => -*self.rng.pick(BIG),
            2 => self.rng.range(-1000, 1000),
            _ => self.small(),
        }
    }

    fn float_lit(&mut self) -> E {
        let s = *self.rng.pick(FLOATS);
        E::Float(s.into(), s.parse().expect("a float"))
    }

    fn qty_lit(&mut self, ty: Ty) -> E {
        let n = if self.rng.chance(1, 2) {
            self.rng.range(0, 30).to_string()
        } else {
            self.rng.pick(&FLOATS[..14]).to_string()
        };
        let v: f64 = n.parse().expect("a number");
        let (unit, factor) = match ty {
            Ty::Time => *self.rng.pick(&[("s", 1.0), ("min", 60.0), ("h", 3600.0)]),
            Ty::Dist => ("m", 1.0),
            _ => ("m/s", 1.0),
        };
        E::Qty(format!("{n}{unit}"), v * factor)
    }

    /// A value of `ty` that stands alone: a literal or a name.
    fn leaf(&mut self, ty: Ty) -> E {
        let names = self.names(ty);
        if !names.is_empty() && self.rng.chance(2, 3) {
            return E::Local(self.rng.pick(&names).name.clone());
        }
        match ty {
            Ty::Int => E::Int(self.int_lit()),
            Ty::Float => self.float_lit(),
            Ty::Bool => E::Bool(self.rng.chance(1, 2)),
            Ty::Time | Ty::Dist | Ty::Speed => self.qty_lit(ty),
            Ty::List => {
                let n = self.rng.below(5) as usize;
                E::ListLit((0..n).map(|_| E::Int(self.small())).collect())
            }
            Ty::Map => {
                let n = 1 + self.rng.below(3) as i64;
                E::MapLit((0..n).map(|k| (k * 2, E::Int(self.small()))).collect())
            }
            Ty::Pt => E::PtLit(Box::new(E::Int(self.small())), Box::new(self.float_lit())),
            Ty::Kind => E::KindLit(self.rng.below(3) as u8),
            Ty::Opt => unreachable!("an optional is only ever a name"),
        }
    }

    fn list_name(&mut self) -> Option<String> {
        let l = self.names(Ty::List);
        (!l.is_empty()).then(|| self.rng.pick(&l).name.clone())
    }

    fn map_name(&mut self) -> Option<String> {
        let l = self.names(Ty::Map);
        (!l.is_empty()).then(|| self.rng.pick(&l).name.clone())
    }

    /// A closure over an int, `x => …` of type `ty`; `pure`: one that cannot fault
    /// (a sort key: how often it runs is not the reference's to say).
    fn closure(&mut self, ty: Ty, d: u32, pure: bool) -> (String, E) {
        let p = self.fresh("x");
        self.scopes.push(vec![Name {
            name: p.clone(),
            ty: Ty::Int,
            mutable: false,
        }]);
        let was = std::mem::replace(&mut self.in_closure, true);
        let body = if pure && ty == Ty::Bool {
            let k = self.rng.range(2, 9);
            let c = *self.rng.pick(&Cmp::ALL);
            let x = if self.rng.chance(1, 2) {
                E::Local(p.clone())
            } else {
                E::Bin(
                    Op::Rem,
                    Box::new(E::Local(p.clone())),
                    Ty::Int,
                    Box::new(E::Int(k)),
                    Ty::Int,
                )
            };
            E::Cmp(c, Box::new(x), Box::new(E::Int(self.small())), Ty::Int)
        } else if pure {
            let k = self.rng.range(2, 9);
            match self.rng.below(3) {
                0 => E::Bin(
                    Op::Rem,
                    Box::new(E::Local(p.clone())),
                    Ty::Int,
                    Box::new(E::Int(k)),
                    Ty::Int,
                ),
                1 => E::Bin(
                    Op::Sub,
                    Box::new(E::Int(k)),
                    Ty::Int,
                    Box::new(E::Bin(
                        Op::Rem,
                        Box::new(E::Local(p.clone())),
                        Ty::Int,
                        Box::new(E::Int(k)),
                        Ty::Int,
                    )),
                    Ty::Int,
                ),
                _ => E::Int(k),
            }
        } else {
            self.e(ty, d)
        };
        self.in_closure = was;
        self.scopes.pop();
        (p, body)
    }

    /// Arguments for function `i`.
    fn call_args(&mut self, i: usize, d: u32) -> Vec<E> {
        let params: Vec<Ty> = self.funcs[i].params.iter().map(|p| p.1).collect();
        params.into_iter().map(|t| self.e(t, d)).collect()
    }

    /// The functions this code may call: those written before it, of the kind asked.
    fn callable(&self, fails: bool) -> Vec<usize> {
        if self.in_closure {
            return Vec::new();
        }
        let upto = self.func.unwrap_or(self.funcs.len()).min(self.funcs.len());
        (0..upto)
            .filter(|&i| self.funcs[i].fails == fails)
            .collect()
    }

    fn e(&mut self, ty: Ty, d: u32) -> E {
        if d == 0 || self.rng.chance(1, 4) {
            if ty == Ty::Opt {
                // An optional is a name, or made from a list or a map.
                return self.opt(d, false);
            }
            return self.leaf(ty);
        }
        let d = d - 1;
        let r = self.rng.below(100);
        let bx = |e: E| Box::new(e);
        match ty {
            Ty::Int => match r {
                0..=29 => {
                    let op =
                        *self
                            .rng
                            .pick(&[Op::Add, Op::Sub, Op::Mul, Op::Add, Op::Div, Op::Rem]);
                    E::Bin(
                        op,
                        bx(self.e(Ty::Int, d)),
                        Ty::Int,
                        bx(self.e(Ty::Int, d)),
                        Ty::Int,
                    )
                }
                30..=33 => E::Neg(bx(self.e(Ty::Int, d)), Ty::Int),
                34..=38 => E::Whole(self.rng.below(3) as u8, bx(self.e(Ty::Float, d))),
                39..=43 => E::If(
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(Ty::Int, d)),
                    bx(self.e(Ty::Int, d)),
                ),
                44..=46 => E::Match(
                    bx(self.e(Ty::Kind, d)),
                    Box::new([self.e(Ty::Int, d), self.e(Ty::Int, d), self.e(Ty::Int, d)]),
                ),
                47..=49 => E::MinMax(
                    self.rng.chance(1, 2),
                    bx(self.e(Ty::Int, d)),
                    bx(self.e(Ty::Int, d)),
                    Ty::Int,
                ),
                50..=55 => match self.callable(false).as_slice() {
                    [] => self.leaf(Ty::Int),
                    c => {
                        let i = *self.rng.pick(c);
                        E::Call(i, self.call_args(i, d))
                    }
                },
                56..=63 => match self.callable(true).as_slice() {
                    [] => self.leaf(Ty::Int),
                    c => {
                        let i = *self.rng.pick(c);
                        let a = self.call_args(i, d);
                        if self.fails_now && self.rng.chance(1, 3) {
                            E::Try(i, a)
                        } else if self.rng.chance(1, 2) {
                            E::FailOr(i, a, bx(self.e(Ty::Int, d)))
                        } else {
                            let v = self.fresh("v");
                            self.scopes.push(vec![Name {
                                name: v.clone(),
                                ty: Ty::Int,
                                mutable: false,
                            }]);
                            let ok = self.e(Ty::Int, d);
                            self.scopes.pop();
                            E::FailMatch(
                                i,
                                a,
                                v,
                                bx(ok),
                                bx(self.e(Ty::Int, d)),
                                bx(self.e(Ty::Int, d)),
                            )
                        }
                    }
                },
                64..=71 => match self.list_name() {
                    None => self.leaf(Ty::Int),
                    Some(xs) => match self.rng.below(5) {
                        0 => E::IndexOr(xs, bx(self.e(Ty::Int, d)), bx(self.e(Ty::Int, d))),
                        1 => E::EndOr(xs, self.rng.chance(1, 2), bx(self.e(Ty::Int, d))),
                        2 => E::Count(xs),
                        3 => {
                            let (p, b) = self.closure(Ty::Bool, d, false);
                            E::FilterCount(xs, p, bx(b))
                        }
                        _ => {
                            let (p, k) = self.closure(Ty::Int, d, true);
                            E::ByOr(xs, self.rng.chance(1, 2), p, bx(k), bx(self.e(Ty::Int, d)))
                        }
                    },
                },
                72..=77 => match self.map_name() {
                    None => self.leaf(Ty::Int),
                    Some(m) => match self.rng.below(3) {
                        0 => E::MapOr(m, bx(self.e(Ty::Int, d)), bx(self.e(Ty::Int, d))),
                        1 => {
                            let lit = self.small();
                            E::MapOrLit(m, bx(self.e(Ty::Int, d)), lit)
                        }
                        _ => E::MapCount(m),
                    },
                },
                78..=81 => {
                    let o = self.opt(d, false);
                    if matches!(o, E::Int(_)) {
                        o
                    } else {
                        E::OptOr(bx(o), bx(self.e(Ty::Int, d)))
                    }
                }
                82..=85 => {
                    let ps = self.names(Ty::Pt);
                    if ps.is_empty() {
                        self.leaf(Ty::Int)
                    } else {
                        E::Field(self.rng.pick(&ps).name.clone(), true)
                    }
                }
                _ => self.leaf(Ty::Int),
            },
            Ty::Float => match r {
                0..=34 => {
                    let op = *self.rng.pick(&[Op::Add, Op::Sub, Op::Mul, Op::FDiv]);
                    let (ta, tb) = *self.rng.pick(&[
                        (Ty::Float, Ty::Float),
                        (Ty::Float, Ty::Float),
                        (Ty::Int, Ty::Float),
                        (Ty::Float, Ty::Int),
                    ]);
                    let (ta, tb) = if op == Op::FDiv && self.rng.chance(1, 4) {
                        *self.rng.pick(&[
                            (Ty::Int, Ty::Int),
                            (Ty::Time, Ty::Time),
                            (Ty::Dist, Ty::Dist),
                        ])
                    } else {
                        (ta, tb)
                    };
                    // `+` and `-` take a whole number beside a float only as a
                    // literal (B8, call G); `*` and `/` take any int.
                    let side = |g: &mut Self, t: Ty| {
                        if t == Ty::Int && matches!(op, Op::Add | Op::Sub) && ta != tb {
                            E::Int(g.rng.range(0, 40))
                        } else {
                            g.e(t, d)
                        }
                    };
                    let a = side(self, ta);
                    let b = side(self, tb);
                    E::Bin(op, bx(a), ta, bx(b), tb)
                }
                35..=39 => E::Neg(bx(self.e(Ty::Float, d)), Ty::Float),
                40..=54 => {
                    let f = *self.rng.pick(&[
                        "sqrt", "exp", "ln", "pow", "sin", "cos", "tan", "asin", "acos", "atan",
                        "atan2",
                    ]);
                    let n = if matches!(f, "pow" | "atan2") { 2 } else { 1 };
                    E::Maths(f, (0..n).map(|_| self.e(Ty::Float, d)).collect())
                }
                55..=60 => E::If(
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(Ty::Float, d)),
                    bx(self.e(Ty::Float, d)),
                ),
                61..=64 => E::MinMax(
                    self.rng.chance(1, 2),
                    bx(self.e(Ty::Float, d)),
                    bx(self.e(Ty::Float, d)),
                    Ty::Float,
                ),
                65..=68 => {
                    let ps = self.names(Ty::Pt);
                    if ps.is_empty() {
                        self.leaf(Ty::Float)
                    } else {
                        E::Field(self.rng.pick(&ps).name.clone(), false)
                    }
                }
                _ => self.leaf(Ty::Float),
            },
            Ty::Bool => match r {
                0..=34 => {
                    let t = *self
                        .rng
                        .pick(&[Ty::Int, Ty::Int, Ty::Float, Ty::Time, Ty::Dist]);
                    let c = *self.rng.pick(&Cmp::ALL);
                    E::Cmp(c, bx(self.e(t, d)), bx(self.e(t, d)), t)
                }
                35..=44 => E::And(bx(self.e(Ty::Bool, d)), bx(self.e(Ty::Bool, d))),
                45..=54 => E::Or(bx(self.e(Ty::Bool, d)), bx(self.e(Ty::Bool, d))),
                55..=59 => E::Not(bx(self.e(Ty::Bool, d))),
                60..=64 => {
                    let lo = self.small();
                    let hi = lo + self.rng.range(-2, 8);
                    E::InRange(bx(self.e(Ty::Int, d)), lo, hi)
                }
                65..=74 => match self.list_name() {
                    None => self.leaf(Ty::Bool),
                    Some(xs) => match self.rng.below(3) {
                        0 => E::Contains(xs, bx(self.e(Ty::Int, d))),
                        1 => {
                            let (p, b) = self.closure(Ty::Bool, d, true);
                            E::Any(xs, p, bx(b))
                        }
                        _ => E::ListEq(bx(E::Local(xs)), bx(self.e(Ty::List, d))),
                    },
                },
                75..=79 => match self.map_name() {
                    None => self.leaf(Ty::Bool),
                    Some(m) => E::MapContains(m, bx(self.e(Ty::Int, d))),
                },
                80..=84 => E::PtEq(bx(self.e(Ty::Pt, d)), bx(self.e(Ty::Pt, d))),
                85..=89 => E::If(
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(Ty::Bool, d)),
                ),
                _ => self.leaf(Ty::Bool),
            },
            Ty::Time | Ty::Dist | Ty::Speed => match r {
                0..=29 => {
                    let op = *self.rng.pick(&[Op::Add, Op::Sub]);
                    E::Bin(op, bx(self.e(ty, d)), ty, bx(self.e(ty, d)), ty)
                }
                30..=49 => {
                    let k = *self.rng.pick(&[Ty::Float, Ty::Float, Ty::Int]);
                    if self.rng.chance(1, 3) {
                        E::Bin(Op::Mul, bx(self.e(k, d)), k, bx(self.e(ty, d)), ty)
                    } else {
                        let op = *self.rng.pick(&[Op::Mul, Op::FDiv]);
                        E::Bin(op, bx(self.e(ty, d)), ty, bx(self.e(k, d)), k)
                    }
                }
                50..=64 => {
                    // Kinds made of others: a distance over a time is a speed, a speed
                    // for a time a distance, a distance over a speed a time.
                    let (a, op, b) = match ty {
                        Ty::Speed => (Ty::Dist, Op::FDiv, Ty::Time),
                        Ty::Dist => (Ty::Speed, Op::Mul, Ty::Time),
                        _ => (Ty::Dist, Op::FDiv, Ty::Speed),
                    };
                    E::Bin(op, bx(self.e(a, d)), a, bx(self.e(b, d)), b)
                }
                65..=69 => E::Neg(bx(self.e(ty, d)), ty),
                70..=76 => E::If(
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(ty, d)),
                    bx(self.e(ty, d)),
                ),
                77..=81 => E::MinMax(
                    self.rng.chance(1, 2),
                    bx(self.e(ty, d)),
                    bx(self.e(ty, d)),
                    ty,
                ),
                _ => self.leaf(ty),
            },
            Ty::List => match (r, self.list_name()) {
                (0..=49, Some(xs)) => {
                    let k = self.rng.below(3) as u8;
                    let (p, b) = match k {
                        0 => self.closure(Ty::Int, d, false),
                        1 => self.closure(Ty::Bool, d, false),
                        _ => self.closure(Ty::Int, d, true),
                    };
                    E::ListFn(k, xs, p, bx(b))
                }
                _ => {
                    let n = self.rng.below(5) as usize;
                    E::ListLit((0..n).map(|_| self.e(Ty::Int, d)).collect())
                }
            },
            Ty::Map => {
                let n = self.rng.below(4) as i64;
                E::MapLit((0..n).map(|k| (k * 3 - 2, self.e(Ty::Int, d))).collect())
            }
            Ty::Pt => match r {
                0..=59 => E::PtLit(bx(self.e(Ty::Int, d)), bx(self.e(Ty::Float, d))),
                60..=74 => E::If(
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(Ty::Pt, d)),
                    bx(self.e(Ty::Pt, d)),
                ),
                _ => self.leaf(Ty::Pt),
            },
            Ty::Kind => match r {
                0..=29 => E::If(
                    bx(self.e(Ty::Bool, d)),
                    bx(self.e(Ty::Kind, d)),
                    bx(self.e(Ty::Kind, d)),
                ),
                _ => self.leaf(Ty::Kind),
            },
            Ty::Opt => self.opt(d, false),
        }
    }

    /// An `int?`: a name of one, an item of a list or a map, an int (a value is
    /// taken where its optional is wanted), or `none` where its type is written.
    fn opt(&mut self, d: u32, none: bool) -> E {
        let names = self.names(Ty::Opt);
        match self.rng.below(6) {
            0 | 1 if !names.is_empty() => E::Local(self.rng.pick(&names).name.clone()),
            2 if none => E::NoneLit,
            3 => match self.list_name() {
                Some(xs) => E::IndexOpt(xs, Box::new(self.e(Ty::Int, d))),
                None => E::Int(self.small()),
            },
            4 => match self.map_name() {
                Some(m) => E::MapOpt(m, Box::new(self.e(Ty::Int, d))),
                None => E::Int(self.small()),
            },
            _ => {
                if none {
                    self.e(Ty::Int, d)
                } else {
                    match self.list_name() {
                        Some(xs) => E::IndexOpt(xs, Box::new(self.e(Ty::Int, d))),
                        None if !names.is_empty() => E::Local(self.rng.pick(&names).name.clone()),
                        None => E::Int(self.small()),
                    }
                }
            }
        }
    }
}

// ---- statements and programs ------------------------------------------------------

/// The types a local may have, the plain ones most often.
const LOCAL_TYS: &[Ty] = &[
    Ty::Int,
    Ty::Int,
    Ty::Int,
    Ty::Float,
    Ty::Float,
    Ty::Bool,
    Ty::Time,
    Ty::Dist,
    Ty::Speed,
    Ty::List,
    Ty::List,
    Ty::Map,
    Ty::Opt,
    Ty::Pt,
    Ty::Kind,
];

const EXPR_DEPTH: u32 = 3;

impl Gen<'_> {
    fn block(&mut self, n: u64, d: u32) -> Vec<S> {
        self.scopes.push(Vec::new());
        let mut out = Vec::new();
        for _ in 0..n {
            if self.budget == 0 {
                break;
            }
            self.budget -= 1;
            if let Some(s) = self.stmt(d) {
                out.push(s);
            }
        }
        self.scopes.pop();
        out
    }

    /// A body nested one level in, with `names` in scope.
    fn body_with(&mut self, names: Vec<Name>, d: u32) -> Vec<S> {
        self.scopes.push(names);
        let n = 1 + self.rng.below(4);
        let b = self.block(n, d.saturating_sub(1));
        self.scopes.pop();
        b
    }

    /// A pure index: a small literal or an int name (no call can run in it, so
    /// which is worked out first, the index or the value, can't show).
    fn index(&mut self) -> E {
        let names: Vec<Name> = self
            .scopes
            .iter()
            .flatten()
            .filter(|n| n.ty == Ty::Int)
            .cloned()
            .collect();
        if !names.is_empty() && self.rng.chance(1, 3) {
            E::Local(self.rng.pick(&names).name.clone())
        } else {
            E::Int(self.rng.range(-1, 5))
        }
    }

    fn mutable_list(&mut self) -> Option<String> {
        let l = self.mutable(Ty::List);
        (!l.is_empty()).then(|| self.rng.pick(&l).clone())
    }

    fn mutable_map(&mut self) -> Option<String> {
        let l = self.mutable(Ty::Map);
        (!l.is_empty()).then(|| self.rng.pick(&l).clone())
    }

    fn int_acc(&mut self) -> Option<String> {
        let l = self.mutable(Ty::Int);
        (!l.is_empty()).then(|| self.rng.pick(&l).clone())
    }

    fn stmt(&mut self, d: u32) -> Option<S> {
        let ed = EXPR_DEPTH;
        let r = self.rng.below(100);
        let nested = d > 0;
        Some(match r {
            0..=24 => {
                let ty = *self.rng.pick(LOCAL_TYS);
                let mutable = self.rng.chance(1, 2) || matches!(ty, Ty::List | Ty::Map);
                let e = match ty {
                    Ty::Opt => self.opt(ed, true),
                    Ty::Map if self.rng.chance(1, 3) => E::MapLit(Vec::new()),
                    _ => self.e(ty, ed),
                };
                let name = self.fresh("l");
                self.declare(&name, ty, mutable);
                S::Let(name, ty, e, mutable)
            }
            25..=44 => {
                let ty = *self.rng.pick(LOCAL_TYS);
                let names = self.mutable(ty);
                if names.is_empty() {
                    return None;
                }
                let n = self.rng.pick(&names).clone();
                let (op, e) = match ty {
                    Ty::Int => {
                        let op =
                            *self
                                .rng
                                .pick(&[None, Some(Op::Add), Some(Op::Sub), Some(Op::Mul)]);
                        (op, self.e(Ty::Int, ed))
                    }
                    Ty::Float => {
                        let op = *self.rng.pick(&[
                            None,
                            Some(Op::Add),
                            Some(Op::Sub),
                            Some(Op::Mul),
                            Some(Op::FDiv),
                        ]);
                        (op, self.e(Ty::Float, ed))
                    }
                    Ty::Time | Ty::Dist | Ty::Speed => match self.rng.below(3) {
                        0 => (None, self.e(ty, ed)),
                        1 => (Some(*self.rng.pick(&[Op::Add, Op::Sub])), self.e(ty, ed)),
                        _ => (
                            Some(*self.rng.pick(&[Op::Mul, Op::FDiv])),
                            self.e(Ty::Float, ed),
                        ),
                    },
                    Ty::Opt => (None, self.opt(ed, true)),
                    _ => (None, self.e(ty, ed)),
                };
                S::Assign(n, op, e)
            }
            45..=54 if nested => {
                let c = self.e(Ty::Bool, ed);
                let a = self.body_with(Vec::new(), d);
                let b = if self.rng.chance(1, 2) {
                    self.body_with(Vec::new(), d)
                } else {
                    Vec::new()
                };
                S::If(c, a, b)
            }
            55..=59 if nested => {
                let lo = self.rng.range(-3, 6);
                let hi = lo + self.rng.range(-1, 6);
                let n = self.fresh("i");
                self.in_loop += 1;
                let body = self.body_with(
                    vec![Name {
                        name: n.clone(),
                        ty: Ty::Int,
                        mutable: false,
                    }],
                    d,
                );
                self.in_loop -= 1;
                S::ForRange(n, lo, hi, body)
            }
            60..=63 if nested => {
                let xs = self.list_name()?;
                let n = self.fresh("e");
                self.in_loop += 1;
                let body = self.body_with(
                    vec![Name {
                        name: n.clone(),
                        ty: Ty::Int,
                        mutable: false,
                    }],
                    d,
                );
                self.in_loop -= 1;
                S::ForList(n, xs, body)
            }
            64..=66 if nested => {
                let m = self.map_name()?;
                let (k, v) = (self.fresh("k"), self.fresh("w"));
                self.in_loop += 1;
                let body = self.body_with(
                    vec![
                        Name {
                            name: k.clone(),
                            ty: Ty::Int,
                            mutable: false,
                        },
                        Name {
                            name: v.clone(),
                            ty: Ty::Int,
                            mutable: false,
                        },
                    ],
                    d,
                );
                self.in_loop -= 1;
                S::ForMap(k, v, m, body)
            }
            67..=70 if nested => {
                let c = self.fresh("c");
                let n = self.rng.range(0, 6);
                self.in_loop += 1;
                // The counter is read, never assigned, by the body.
                let body = self.body_with(
                    vec![Name {
                        name: c.clone(),
                        ty: Ty::Int,
                        mutable: false,
                    }],
                    d,
                );
                self.in_loop -= 1;
                self.declare(&c, Ty::Int, false);
                S::While(c, n, body)
            }
            71..=73 if self.in_loop > 0 => {
                let c = self.e(Ty::Bool, 1);
                let s = if self.rng.chance(1, 2) {
                    S::Break
                } else {
                    S::Continue
                };
                S::If(c, vec![s], Vec::new())
            }
            74..=79 => {
                let xs = self.mutable_list()?;
                match self.rng.below(4) {
                    0 => S::Add(xs, self.e(Ty::Int, ed)),
                    1 => {
                        let e = self.e(Ty::Int, ed);
                        S::Insert(xs, e, self.index())
                    }
                    2 => {
                        let acc = self.int_acc()?;
                        S::RemoveInto(xs, self.index(), acc)
                    }
                    _ => {
                        let i = self.index();
                        S::SetItem(xs, i, self.rng.chance(1, 2), self.e(Ty::Int, ed))
                    }
                }
            }
            80..=84 => {
                let m = self.mutable_map()?;
                let k = self.index();
                match self.rng.below(3) {
                    0 => S::MapSet(m, k, self.e(Ty::Int, ed)),
                    1 => S::MapBump(m, k, self.e(Ty::Int, ed)),
                    _ => {
                        let acc = self.int_acc()?;
                        S::MapRemoveInto(m, k, acc)
                    }
                }
            }
            85..=87 if nested => {
                let os = self.names(Ty::Opt);
                if os.is_empty() {
                    return None;
                }
                let o = self.rng.pick(&os).name.clone();
                let v = self.fresh("s");
                let a = self.body_with(
                    vec![Name {
                        name: v.clone(),
                        ty: Ty::Int,
                        mutable: false,
                    }],
                    d,
                );
                let b = self.body_with(Vec::new(), d);
                S::IfLet(v, o, a, b)
            }
            88..=90 if nested => {
                let k = self.e(Ty::Kind, ed);
                let arms = [
                    self.body_with(Vec::new(), d),
                    self.body_with(Vec::new(), d),
                    self.body_with(Vec::new(), d),
                ];
                S::MatchKind(k, Box::new(arms))
            }
            91..=95 if self.fails_now => S::FailIf(self.e(Ty::Bool, ed), self.rng.chance(1, 2)),
            96 if self.func.is_none() && self.scopes.len() > 2 => {
                S::If(self.e(Ty::Bool, 2), vec![S::Return], Vec::new())
            }
            _ => {
                if self.outs.is_empty()
                    || self.in_closure
                    || !(self.func.is_none() || self.fails_now)
                {
                    return None;
                }
                let o = self.outs[self.rng.index(self.outs.len())].clone();
                let op = match o.ty {
                    Ty::Int if self.rng.chance(1, 2) => Some(Op::Add),
                    _ => None,
                };
                S::Assign(o.name, op, self.e(o.ty, ed))
            }
        })
    }
}

/// A program, generated from `rng`.
pub fn program(rng: &mut Rng) -> Program {
    let mut outs = Vec::new();
    for (prefix, ty, n) in [
        ("oi", Ty::Int, 3),
        ("of", Ty::Float, 2),
        ("ob", Ty::Bool, 1),
        ("ot", Ty::Time, 1),
        ("od", Ty::Dist, 1),
    ] {
        for i in 0..n {
            outs.push(Out {
                name: format!("{prefix}{i}"),
                ty,
            });
        }
    }
    let mut g = Gen {
        rng,
        scopes: Vec::new(),
        next: 0,
        funcs: Vec::new(),
        outs,
        in_loop: 0,
        func: None,
        in_closure: false,
        fails_now: false,
        budget: 70,
    };
    let nfuncs = g.rng.below(5) as usize;
    for i in 0..nfuncs {
        let fails = g.rng.chance(1, 2);
        let params: Vec<(String, Ty)> = (0..1 + g.rng.below(3))
            .map(|_| {
                let t = *g.rng.pick(&[Ty::Int, Ty::Int, Ty::Float]);
                (g.fresh("a"), t)
            })
            .collect();
        g.func = Some(i);
        g.fails_now = fails;
        g.scopes = vec![
            params
                .iter()
                .map(|(n, t)| Name {
                    name: n.clone(),
                    ty: *t,
                    mutable: false,
                })
                .collect(),
        ];
        let n = g.rng.below(5);
        let body = g.block(n, 2);
        g.scopes.push(Vec::new());
        let ret = g.e(Ty::Int, EXPR_DEPTH);
        g.scopes.clear();
        g.funcs.push(Func {
            params,
            fails,
            body,
            ret,
        });
    }
    g.func = None;
    g.fails_now = false;
    g.scopes = vec![Vec::new()];
    let n = 4 + g.rng.below(10);
    let mut go = Vec::new();
    for _ in 0..n {
        if let Some(s) = g.stmt(3) {
            go.push(s);
        }
    }
    // Every answer is written at the end.
    for o in g.outs.clone() {
        let e = g.e(o.ty, EXPR_DEPTH);
        go.push(S::Assign(o.name, None, e));
    }
    Program {
        outs: g.outs,
        funcs: g.funcs,
        go,
    }
}

// ---- the oracle -------------------------------------------------------------------

/// A value as the oracle holds it. Quantities are floats in their base unit.
#[derive(Clone, Debug, PartialEq)]
pub enum V {
    I(i64),
    F(f64),
    B(bool),
    L(Vec<i64>),
    /// Entries in the order their keys were added.
    M(Vec<(i64, i64)>),
    O(Option<i64>),
    P(i64, f64),
    K(u8),
}

impl V {
    fn i(&self) -> i64 {
        match self {
            V::I(n) => *n,
            other => panic!("the oracle wanted an int, found {other:?}"),
        }
    }
    fn f(&self) -> f64 {
        match self {
            V::F(x) => *x,
            V::I(n) => *n as f64,
            other => panic!("the oracle wanted a float, found {other:?}"),
        }
    }
    fn b(&self) -> bool {
        match self {
            V::B(b) => *b,
            other => panic!("the oracle wanted a bool, found {other:?}"),
        }
    }
    fn l(&self) -> &[i64] {
        match self {
            V::L(l) => l,
            other => panic!("the oracle wanted a list, found {other:?}"),
        }
    }
    fn m(&self) -> &[(i64, i64)] {
        match self {
            V::M(m) => m,
            other => panic!("the oracle wanted a map, found {other:?}"),
        }
    }
    fn o(&self) -> Option<i64> {
        match self {
            V::O(o) => *o,
            V::I(n) => Some(*n),
            other => panic!("the oracle wanted an optional, found {other:?}"),
        }
    }
    /// The bits the compiled code keeps an answer in.
    pub fn bits(&self) -> u64 {
        match self {
            V::I(n) => *n as u64,
            V::F(x) => x.to_bits(),
            V::B(b) => u64::from(*b),
            other => panic!("not an answer: {other:?}"),
        }
    }
}

/// Why a run of the oracle stopped early.
enum Stop {
    /// The run fails: overflow, a zero divisor, a write outside a list.
    Fault(String),
    /// `fail .bad` (false) or `.worse` (true).
    Fail(bool),
    Break,
    Continue,
    Return,
}

type R<T> = Result<T, Stop>;

/// What a program gives: its answers by name, or a failed run.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done(Vec<(String, u64)>),
    Fault(String),
}

struct Eval<'p> {
    p: &'p Program,
    outs: Vec<(String, V)>,
    scopes: Vec<Vec<(String, V)>>,
    steps: u64,
    /// A sine, cosine or tangent of an angle past 2^20·π/2 was taken, where Patina's
    /// are decided not to be libm's bits (`patina_ir::maths`): the oracle cannot say.
    undecided: bool,
}

/// Past this many radians `sin`, `cos` and `tan` are not libm's (2^20·π/2).
const MEDIUM_MOST: f64 = 1_647_099.0;

fn fault<T>(why: &str) -> R<T> {
    Err(Stop::Fault(why.into()))
}

fn int_op(op: Op, a: i64, b: i64) -> R<i64> {
    match op {
        Op::Add => a.checked_add(b).map_or_else(|| fault("`+` overflowed"), Ok),
        Op::Sub => a.checked_sub(b).map_or_else(|| fault("`-` overflowed"), Ok),
        Op::Mul => a.checked_mul(b).map_or_else(|| fault("`*` overflowed"), Ok),
        Op::Div => {
            if b == 0 {
                return fault("`div` by zero");
            }
            if a == i64::MIN && b == -1 {
                return fault("`div` overflowed");
            }
            let q = a / b;
            Ok(if a % b != 0 && ((a < 0) != (b < 0)) {
                q - 1
            } else {
                q
            })
        }
        Op::Rem => {
            if b == 0 {
                return fault("`%` by zero");
            }
            if b == -1 {
                return Ok(0);
            }
            let r = a % b;
            Ok(if r != 0 && ((r < 0) != (b < 0)) {
                r + b
            } else {
                r
            })
        }
        Op::FDiv => unreachable!("`/` of ints is a float"),
    }
}

fn float_op(op: Op, a: f64, b: f64) -> f64 {
    match op {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        Op::FDiv => a / b,
        _ => unreachable!("not a float operation: {op:?}"),
    }
}

/// `max`/`min` of two floats as the lowering has them: the first when the comparison
/// (`>=`, `<=`) picks it, else the second. So `-0` and `0` give the first, and a NaN
/// gives the second (`max(NaN, 1.0)` is `1.0`, `max(1.0, NaN)` NaN).
fn fminmax(max: bool, a: f64, b: f64) -> f64 {
    let first = if max { a >= b } else { a <= b };
    if first { a } else { b }
}

fn cmp<T: PartialOrd>(c: Cmp, a: T, b: T) -> bool {
    match c {
        Cmp::Eq => a == b,
        Cmp::Ne => a != b,
        Cmp::Lt => a < b,
        Cmp::Le => a <= b,
        Cmp::Gt => a > b,
        Cmp::Ge => a >= b,
    }
}

/// Round to a whole number the language's way, saturating: `round` takes halves
/// away from zero.
fn whole(k: u8, x: f64) -> i64 {
    let r = match k {
        0 => x.round(),
        1 => x.floor(),
        _ => x.ceil(),
    };
    r as i64
}

fn maths(f: &str, a: &[f64]) -> f64 {
    match f {
        "sqrt" => libm::sqrt(a[0]),
        "exp" => libm::exp(a[0]),
        "ln" => libm::log(a[0]),
        "pow" => libm::pow(a[0], a[1]),
        "sin" => libm::sin(a[0]),
        "cos" => libm::cos(a[0]),
        "tan" => libm::tan(a[0]),
        "asin" => libm::asin(a[0]),
        "acos" => libm::acos(a[0]),
        "atan" => libm::atan(a[0]),
        "atan2" => libm::atan2(a[0], a[1]),
        other => unreachable!("no maths function {other}"),
    }
}

impl Eval<'_> {
    fn get(&self, n: &str) -> V {
        for s in self.scopes.iter().rev() {
            if let Some((_, v)) = s.iter().rev().find(|(m, _)| m == n) {
                return v.clone();
            }
        }
        self.outs
            .iter()
            .find(|(m, _)| m == n)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("the oracle has no `{n}`"))
    }

    fn set(&mut self, n: &str, v: V) {
        for s in self.scopes.iter_mut().rev() {
            if let Some(slot) = s.iter_mut().rev().find(|(m, _)| m == n) {
                slot.1 = v;
                return;
            }
        }
        let slot = self
            .outs
            .iter_mut()
            .find(|(m, _)| m == n)
            .unwrap_or_else(|| panic!("the oracle has no `{n}`"));
        slot.1 = v;
    }

    fn declare(&mut self, n: &str, v: V) {
        self.scopes
            .last_mut()
            .expect("a scope")
            .push((n.to_string(), v));
    }

    fn tick(&mut self) -> R<()> {
        self.steps += 1;
        if self.steps > 2_000_000 {
            panic!("the oracle ran too long: the generator wrote an endless loop");
        }
        Ok(())
    }

    /// Call function `i` with `args` worked out already.
    fn call(&mut self, i: usize, args: Vec<V>) -> R<i64> {
        let f = &self.p.funcs[i];
        let frame: Vec<(String, V)> = f
            .params
            .iter()
            .zip(args)
            .map(|((n, t), v)| (n.clone(), if *t == Ty::Float { V::F(v.f()) } else { v }))
            .collect();
        let saved = std::mem::replace(&mut self.scopes, vec![frame]);
        let out = (|| {
            self.block(&f.body)?;
            self.scopes.push(Vec::new());
            Ok(self.e(&f.ret)?.i())
        })();
        self.scopes = saved;
        out
    }

    fn args(&mut self, a: &[E]) -> R<Vec<V>> {
        a.iter().map(|e| self.e(e)).collect()
    }

    /// A failing function's call, handled: its work and its arguments' undone when
    /// it fails.
    fn handled(&mut self, i: usize, a: &[E]) -> R<Result<i64, bool>> {
        let before = self.outs.clone();
        let out = self.args(a).and_then(|args| self.call(i, args));
        match out {
            Ok(v) => Ok(Ok(v)),
            Err(Stop::Fail(worse)) => {
                self.outs = before;
                Ok(Err(worse))
            }
            Err(other) => Err(other),
        }
    }

    fn closure(&mut self, p: &str, x: i64, body: &E) -> R<V> {
        self.scopes.push(vec![(p.to_string(), V::I(x))]);
        let v = self.e(body);
        self.scopes.pop();
        v
    }

    fn e(&mut self, e: &E) -> R<V> {
        self.tick()?;
        Ok(match e {
            E::Int(n) => V::I(*n),
            E::Float(_, x) | E::Qty(_, x) => V::F(*x),
            E::Bool(b) => V::B(*b),
            E::Local(n) => self.get(n),
            E::Bin(op, a, ta, b, tb) => {
                let (x, y) = (self.e(a)?, self.e(b)?);
                if *ta == Ty::Int && *tb == Ty::Int && *op != Op::FDiv {
                    V::I(int_op(*op, x.i(), y.i())?)
                } else {
                    V::F(float_op(*op, x.f(), y.f()))
                }
            }
            E::Neg(a, t) => {
                let x = self.e(a)?;
                if *t == Ty::Int {
                    V::I(
                        x.i()
                            .checked_neg()
                            .map_or_else(|| fault("`-` overflowed"), Ok)?,
                    )
                } else {
                    V::F(-x.f())
                }
            }
            E::Not(a) => V::B(!self.e(a)?.b()),
            E::Cmp(c, a, b, t) => {
                let (x, y) = (self.e(a)?, self.e(b)?);
                V::B(if *t == Ty::Int {
                    cmp(*c, x.i(), y.i())
                } else {
                    cmp(*c, x.f(), y.f())
                })
            }
            E::And(a, b) => V::B(self.e(a)?.b() && self.e(b)?.b()),
            E::Or(a, b) => V::B(self.e(a)?.b() || self.e(b)?.b()),
            E::InRange(x, lo, hi) => {
                let x = self.e(x)?.i();
                V::B(*lo <= x && x <= *hi)
            }
            E::If(c, a, b) => {
                if self.e(c)?.b() {
                    self.e(a)?
                } else {
                    self.e(b)?
                }
            }
            E::Match(k, arms) => match self.e(k)? {
                V::K(k) => self.e(&arms[k as usize])?,
                other => panic!("a kind wanted, found {other:?}"),
            },
            E::MinMax(max, a, b, t) => {
                let (x, y) = (self.e(a)?, self.e(b)?);
                if *t == Ty::Int {
                    V::I(if *max {
                        x.i().max(y.i())
                    } else {
                        x.i().min(y.i())
                    })
                } else {
                    V::F(fminmax(*max, x.f(), y.f()))
                }
            }
            E::Whole(k, x) => V::I(whole(*k, self.e(x)?.f())),
            E::Maths(f, a) => {
                let a: Vec<f64> = self.args(a)?.iter().map(V::f).collect();
                if matches!(*f, "sin" | "cos" | "tan") && a[0].abs() >= MEDIUM_MOST {
                    self.undecided |= a[0].is_finite();
                }
                V::F(maths(f, &a))
            }
            E::Call(i, a) => {
                let args = self.args(a)?;
                V::I(self.call(*i, args)?)
            }
            E::FailOr(i, a, d) => match self.handled(*i, a)? {
                Ok(v) => V::I(v),
                Err(_) => self.e(d)?,
            },
            E::FailMatch(i, a, v, ok, bad, worse) => match self.handled(*i, a)? {
                Ok(x) => {
                    self.scopes.push(vec![(v.clone(), V::I(x))]);
                    let out = self.e(ok);
                    self.scopes.pop();
                    out?
                }
                Err(false) => self.e(bad)?,
                Err(true) => self.e(worse)?,
            },
            E::Try(i, a) => {
                let args = self.args(a)?;
                V::I(self.call(*i, args)?)
            }
            E::IndexOr(xs, i, d) => {
                let i = self.e(i)?.i();
                let l = self.get(xs);
                match usize::try_from(i).ok().and_then(|i| l.l().get(i).copied()) {
                    Some(v) => V::I(v),
                    None => self.e(d)?,
                }
            }
            E::EndOr(xs, last, d) => {
                let l = self.get(xs);
                let got = if *last { l.l().last() } else { l.l().first() };
                match got {
                    Some(v) => V::I(*v),
                    None => self.e(d)?,
                }
            }
            E::Count(xs) => V::I(self.get(xs).l().len() as i64),
            E::Contains(xs, x) => {
                let x = self.e(x)?.i();
                V::B(self.get(xs).l().contains(&x))
            }
            E::Any(xs, p, b) => {
                let l = self.get(xs).l().to_vec();
                let mut any = false;
                for x in l {
                    if self.closure(p, x, b)?.b() {
                        any = true;
                        break;
                    }
                }
                V::B(any)
            }
            E::FilterCount(xs, p, b) => {
                let l = self.get(xs).l().to_vec();
                let mut n = 0;
                for x in l {
                    if self.closure(p, x, b)?.b() {
                        n += 1;
                    }
                }
                V::I(n)
            }
            E::ByOr(xs, max, p, k, d) => {
                let l = self.get(xs).l().to_vec();
                let mut best: Option<(i64, i64)> = None;
                for x in l {
                    let key = self.closure(p, x, k)?.i();
                    let better = match best {
                        None => true,
                        Some((_, b)) => {
                            if *max {
                                key > b
                            } else {
                                key < b
                            }
                        }
                    };
                    if better {
                        best = Some((x, key));
                    }
                }
                match best {
                    Some((x, _)) => V::I(x),
                    None => self.e(d)?,
                }
            }
            E::ListLit(items) => {
                let mut l = Vec::new();
                for i in items {
                    l.push(self.e(i)?.i());
                }
                V::L(l)
            }
            E::ListFn(k, xs, p, b) => {
                let l = self.get(xs).l().to_vec();
                match k {
                    0 => {
                        let mut out = Vec::new();
                        for x in l {
                            out.push(self.closure(p, x, b)?.i());
                        }
                        V::L(out)
                    }
                    1 => {
                        let mut out = Vec::new();
                        for x in l {
                            if self.closure(p, x, b)?.b() {
                                out.push(x);
                            }
                        }
                        V::L(out)
                    }
                    _ => {
                        let mut keyed = Vec::new();
                        for x in l {
                            keyed.push((self.closure(p, x, b)?.i(), x));
                        }
                        keyed.sort_by_key(|(k, _)| *k);
                        V::L(keyed.into_iter().map(|(_, x)| x).collect())
                    }
                }
            }
            E::MapOr(m, k, d) => {
                let k = self.e(k)?.i();
                match self.get(m).m().iter().find(|(x, _)| *x == k) {
                    Some((_, v)) => V::I(*v),
                    None => self.e(d)?,
                }
            }
            E::MapOrLit(m, k, d) => {
                let k = self.e(k)?.i();
                V::I(
                    self.get(m)
                        .m()
                        .iter()
                        .find(|(x, _)| *x == k)
                        .map_or(*d, |(_, v)| *v),
                )
            }
            E::MapCount(m) => V::I(self.get(m).m().len() as i64),
            E::MapContains(m, k) => {
                let k = self.e(k)?.i();
                V::B(self.get(m).m().iter().any(|(x, _)| *x == k))
            }
            E::MapLit(entries) => {
                let mut m = Vec::new();
                for (k, v) in entries {
                    m.push((*k, self.e(v)?.i()));
                }
                V::M(m)
            }
            E::OptOr(o, d) => match self.e(o)?.o() {
                Some(v) => V::I(v),
                None => self.e(d)?,
            },
            E::IndexOpt(xs, i) => {
                let i = self.e(i)?.i();
                let l = self.get(xs);
                V::O(usize::try_from(i).ok().and_then(|i| l.l().get(i).copied()))
            }
            E::MapOpt(m, k) => {
                let k = self.e(k)?.i();
                V::O(
                    self.get(m)
                        .m()
                        .iter()
                        .find(|(x, _)| *x == k)
                        .map(|(_, v)| *v),
                )
            }
            E::NoneLit => V::O(None),
            E::PtLit(a, b) => {
                let a = self.e(a)?.i();
                let b = self.e(b)?.f();
                V::P(a, b)
            }
            E::Field(p, a) => match self.get(p) {
                V::P(x, y) => {
                    if *a {
                        V::I(x)
                    } else {
                        V::F(y)
                    }
                }
                other => panic!("a Pt wanted, found {other:?}"),
            },
            E::PtEq(a, b) => match (self.e(a)?, self.e(b)?) {
                (V::P(a1, b1), V::P(a2, b2)) => V::B(a1 == a2 && b1 == b2),
                other => panic!("two Pts wanted, found {other:?}"),
            },
            E::ListEq(a, b) => {
                let (x, y) = (self.e(a)?, self.e(b)?);
                V::B(x.l() == y.l())
            }
            E::KindLit(k) => V::K(*k),
        })
    }

    fn block(&mut self, body: &[S]) -> R<()> {
        self.scopes.push(Vec::new());
        let out = body.iter().try_for_each(|s| self.s(s));
        self.scopes.pop();
        out
    }

    /// A loop's body: `Ok(true)` to go on, `Ok(false)` after a `break`.
    fn turn(&mut self, names: Vec<(String, V)>, body: &[S]) -> R<bool> {
        self.scopes.push(names);
        let out = self.block(body);
        self.scopes.pop();
        match out {
            Ok(()) | Err(Stop::Continue) => Ok(true),
            Err(Stop::Break) => Ok(false),
            Err(other) => Err(other),
        }
    }

    fn list_mut(&mut self, xs: &str, f: impl FnOnce(&mut Vec<i64>) -> R<()>) -> R<()> {
        let mut l = self.get(xs).l().to_vec();
        f(&mut l)?;
        self.set(xs, V::L(l));
        Ok(())
    }

    fn bump(&mut self, acc: &str, by: i64) -> R<()> {
        let v = int_op(Op::Add, self.get(acc).i(), by)?;
        self.set(acc, V::I(v));
        Ok(())
    }

    fn s(&mut self, s: &S) -> R<()> {
        self.tick()?;
        match s {
            S::Let(n, ty, e, _) => {
                let v = self.e(e)?;
                let v = match ty {
                    Ty::Opt => V::O(v.o()),
                    Ty::Float | Ty::Time | Ty::Dist | Ty::Speed => V::F(v.f()),
                    _ => v,
                };
                self.declare(n, v);
            }
            S::Assign(n, op, e) => {
                let rhs = self.e(e)?;
                let cur = self.get(n);
                let v = match (op, &cur) {
                    (None, V::O(_)) => V::O(rhs.o()),
                    (None, V::F(_)) => V::F(rhs.f()),
                    (None, _) => rhs,
                    (Some(op), V::I(a)) => V::I(int_op(*op, *a, rhs.i())?),
                    (Some(op), V::F(a)) => V::F(float_op(*op, *a, rhs.f())),
                    (Some(_), other) => panic!("`op=` on {other:?}"),
                };
                self.set(n, v);
            }
            S::If(c, a, b) => {
                if self.e(c)?.b() {
                    self.block(a)?;
                } else {
                    self.block(b)?;
                }
            }
            S::ForRange(n, lo, hi, body) => {
                for i in *lo..=*hi {
                    if !self.turn(vec![(n.clone(), V::I(i))], body)? {
                        break;
                    }
                }
            }
            S::ForList(n, xs, body) => {
                // Over the list as it was when the loop began.
                let l = self.get(xs).l().to_vec();
                for x in l {
                    if !self.turn(vec![(n.clone(), V::I(x))], body)? {
                        break;
                    }
                }
            }
            S::ForMap(k, v, m, body) => {
                let entries = self.get(m).m().to_vec();
                for (x, y) in entries {
                    if !self.turn(vec![(k.clone(), V::I(x)), (v.clone(), V::I(y))], body)? {
                        break;
                    }
                }
            }
            S::While(c, n, body) => {
                self.declare(c, V::I(0));
                while self.get(c).i() < *n {
                    let next = self.get(c).i() + 1;
                    self.set(c, V::I(next));
                    if !self.turn(Vec::new(), body)? {
                        break;
                    }
                }
            }
            S::Break => return Err(Stop::Break),
            S::Continue => return Err(Stop::Continue),
            S::Add(xs, e) => {
                let v = self.e(e)?.i();
                self.list_mut(xs, |l| {
                    l.push(v);
                    Ok(())
                })?;
            }
            S::Insert(xs, e, i) => {
                let v = self.e(e)?.i();
                let i = self.e(i)?.i();
                self.list_mut(xs, |l| match usize::try_from(i) {
                    Ok(i) if i <= l.len() => {
                        l.insert(i, v);
                        Ok(())
                    }
                    _ => fault("insert outside the list"),
                })?;
            }
            S::RemoveInto(xs, i, acc) => {
                let i = self.e(i)?.i();
                let mut got = None;
                self.list_mut(xs, |l| {
                    if let Ok(i) = usize::try_from(i)
                        && i < l.len()
                    {
                        got = Some(l.remove(i));
                    }
                    Ok(())
                })?;
                if let Some(r) = got {
                    self.bump(acc, r)?;
                }
            }
            S::SetItem(xs, i, plus, e) => {
                let v = self.e(e)?.i();
                let i = self.e(i)?.i();
                let plus = *plus;
                self.list_mut(xs, |l| match usize::try_from(i) {
                    Ok(i) if i < l.len() => {
                        l[i] = if plus { int_op(Op::Add, l[i], v)? } else { v };
                        Ok(())
                    }
                    _ => fault("a write outside the list"),
                })?;
            }
            S::MapSet(m, k, e) | S::MapBump(m, k, e) => {
                let v = self.e(e)?.i();
                let k = self.e(k)?.i();
                let mut entries = self.get(m).m().to_vec();
                match entries.iter_mut().find(|(x, _)| *x == k) {
                    Some(slot) => {
                        slot.1 = if matches!(s, S::MapBump(..)) {
                            int_op(Op::Add, slot.1, v)?
                        } else {
                            v
                        };
                    }
                    None => entries.push((k, v)),
                }
                self.set(m, V::M(entries));
            }
            S::MapRemoveInto(m, k, acc) => {
                let k = self.e(k)?.i();
                let mut entries = self.get(m).m().to_vec();
                if let Some(at) = entries.iter().position(|(x, _)| *x == k) {
                    let (_, v) = entries.remove(at);
                    self.set(m, V::M(entries));
                    self.bump(acc, v)?;
                }
            }
            S::IfLet(v, o, a, b) => match self.get(o).o() {
                Some(x) => {
                    self.scopes.push(vec![(v.clone(), V::I(x))]);
                    let out = self.block(a);
                    self.scopes.pop();
                    out?;
                }
                None => self.block(b)?,
            },
            S::MatchKind(k, arms) => match self.e(k)? {
                V::K(k) => self.block(&arms[k as usize])?,
                other => panic!("a kind wanted, found {other:?}"),
            },
            S::FailIf(c, worse) => {
                if self.e(c)?.b() {
                    return Err(Stop::Fail(*worse));
                }
            }
            S::Return => return Err(Stop::Return),
        }
        Ok(())
    }
}

impl Program {
    /// What the program must give: the oracle's run of `go`. `None` when it takes a
    /// sine, cosine or tangent of an angle past 2^20·π/2, where Patina's are decided
    /// not to be libm's: then only the paths are held to each other.
    pub fn expected(&self) -> Option<Outcome> {
        let mut ev = Eval {
            p: self,
            outs: self
                .outs
                .iter()
                .map(|o| {
                    let zero = match o.ty {
                        Ty::Int => V::I(0),
                        Ty::Bool => V::B(false),
                        _ => V::F(0.0),
                    };
                    (o.name.clone(), zero)
                })
                .collect(),
            scopes: vec![Vec::new()],
            steps: 0,
            undecided: false,
        };
        let out = self.go.iter().try_for_each(|s| ev.s(s));
        if ev.undecided {
            return None;
        }
        Some(match out {
            Ok(()) | Err(Stop::Return) => {
                Outcome::Done(ev.outs.iter().map(|(n, v)| (n.clone(), v.bits())).collect())
            }
            Err(Stop::Fault(why)) => Outcome::Fault(why),
            Err(Stop::Fail(_)) => panic!("a `fail` escaped `go`: the generator's mistake"),
            Err(Stop::Break | Stop::Continue) => panic!("a `break` outside a loop"),
        })
    }
}
