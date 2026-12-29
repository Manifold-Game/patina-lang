//! The optimiser: passes over finished PIR that remove what the fuel meter would
//! charge and Cranelift would remove after it (docs/compiler-architecture.md, "The IR:
//! PIR": the compiler's own optimiser does what Cranelift cannot see for it).
//!
//! One unit of fuel is one wasm operator, counted before Cranelift optimises
//! (`manifold-wasm-meter`'s cost table). Code that checks a constant (`2 == 0`, the
//! divisor of `% 2` against -1) or copies a local only to read the copy once is cheap
//! once compiled, and still charged. [`function`] takes it out when a body is lowered,
//! so the cached body, `--emit pir`, the interpreter's tests and the wasm all see the
//! same code:
//!
//! - **Propagation.** One forward walk keeps, for each local, the constant it holds or
//!   the local it is a copy of, and puts that in place of each read. Paths meet at a
//!   block's end, an `if`'s end and every branch to a block (what agrees is kept); a
//!   loop starts from what held before it, less every local its body writes, which
//!   holds on every pass through it, so one walk suffices.
//! - **Folding.** An operation on constants becomes its value, with wasm's semantics
//!   (wrapping, masked shift counts, comparisons to 0 or 1). An operation that would
//!   trap (a zero divisor, the smallest int over -1) and a float operation whose
//!   value is a NaN are left to run, so the trap, and the engine's NaN rewrite, are
//!   as they were. An `if` or `br_if` on a constant becomes the branch it takes.
//! - **Dead code.** What follows a `br`, `return`, `trap` or fault in its list is
//!   never run and goes; a `set` of a local nothing reads goes, when what it works
//!   out has no effect and cannot trap.
//!
//! Faults keep their line: a fault is removed only where its condition is proved
//! false, and every `Pos` row stays where it was. Nothing here adds an operator to any
//! path, so a body never costs more fuel than it did. Each pass is a pure function of
//! the body: no map's iteration order reaches its output.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use crate::{BinOp, Expr, Function, Inst, Local, Operand, UnOp, ValTy};

thread_local! {
    static ON: Cell<bool> = const { Cell::new(true) };
}

/// Whether the optimiser runs (it does, unless a test turned it off with
/// [`without`]).
pub fn enabled() -> bool {
    ON.with(Cell::get)
}

/// `f`, with the optimiser off: lowering gives what it gave before the optimiser
/// existed (tests compare the two).
pub fn without<R>(f: impl FnOnce() -> R) -> R {
    let before = ON.with(|on| on.replace(false));
    let out = f();
    ON.with(|on| on.set(before));
    out
}

/// How deeply nested a body these passes take. They recurse once a level, and
/// lowering must fit a 1 MiB stack at the parser's deepest nesting (call K,
/// `tests/review_depth.rs`): a body nested deeper is left as lowering made it.
/// Generated code nests about three levels a source level, so this is about twenty
/// levels of source.
pub const MAX_DEPTH: usize = 64;

/// Fold, propagate and drop dead code in `f` (the module docs).
pub fn function(f: &mut Function) {
    if !enabled() || depth(&f.body) > MAX_DEPTH {
        return;
    }
    let body = std::mem::take(&mut f.body);
    let mut fold = Fold { labels: Vec::new() };
    let mut st = Some(Env::default());
    f.body = fold.list(body, &mut st);
    dead_sets(f);
    let mut counts = vec![0u32; f.locals.len()];
    reads(&f.body, &mut counts);
    if negate_compares(&mut f.body, &counts) {
        dead_sets(f);
    }
    if f.locals.len() > MANY_LOCALS {
        share_locals(f);
    }
}

/// The most locals a function keeps as lowering numbered them: past it,
/// [`share_locals`] runs. A wasm function may have 50,000, and a function of
/// hundreds of waits, each putting back what is live across it, passes that.
pub const MANY_LOCALS: usize = 10_000;

/// Give the locals of `f` whose uses don't overlap one number between them. Such a
/// local is written before anything reads it, in the innermost list of instructions
/// that holds all of its uses, so whatever another left in it is never seen; it is
/// in use from there to the last instruction of that list that names it. Every
/// other local (a parameter, one that paths set apart from where they meet) keeps a
/// number of its own.
pub fn share_locals(f: &mut Function) {
    let mut uses = Uses {
        homes: vec![None; f.locals.len()],
        path: Vec::new(),
        lists: 0,
    };
    uses.list(&f.body);
    let mut give = Give {
        homes: uses.homes,
        types: &f.locals,
        map: vec![None; f.locals.len()],
        locals: f.params.clone(),
        free: BTreeMap::new(),
        starts: BTreeMap::new(),
        lists: 0,
    };
    for (l, h) in give.homes.iter().enumerate() {
        match h {
            _ if l < f.params.len() => give.map[l] = Some(Local(l as u32)),
            Some(h) if h.set_first => {
                give.starts.entry((h.list, h.first)).or_default().push(l);
            }
            Some(_) => {
                give.locals.push(f.locals[l]);
                give.map[l] = Some(Local(give.locals.len() as u32 - 1));
            }
            None => {}
        }
    }
    give.list(&f.body);
    let (map, locals) = (give.map, give.locals);
    // One nothing names has no number; nothing asks for it.
    let map: Vec<Local> = map.into_iter().map(|l| l.unwrap_or(Local(0))).collect();
    rename(&mut f.body, &map);
    f.locals = locals;
}

/// Where a local is used: the innermost list that holds every use, and the first and
/// last of its instructions that name it, itself or inside it.
#[derive(Clone, Debug)]
struct Home {
    /// The way to the list: each list's number and the instruction it is in.
    path: Vec<(usize, usize)>,
    list: usize,
    first: usize,
    last: usize,
    /// The first of them writes it, and reads it nowhere.
    set_first: bool,
}

struct Uses {
    homes: Vec<Option<Home>>,
    /// The lists being walked, outermost first: each one's number, and where in it.
    path: Vec<(usize, usize)>,
    lists: usize,
}

impl Uses {
    fn list(&mut self, body: &[Inst]) {
        self.path.push((self.lists, 0));
        self.lists += 1;
        for (k, i) in body.iter().enumerate() {
            self.path.last_mut().expect("this list").1 = k;
            operands(i, &mut |o| {
                if let Operand::Local(l) = o {
                    Self::used(&mut self.homes[l.0 as usize], &self.path, false);
                }
            });
            for l in results(i) {
                Self::used(&mut self.homes[l.0 as usize], &self.path, true);
            }
            match i {
                Inst::Block(b) | Inst::Loop(b) => self.list(b),
                Inst::If {
                    then, otherwise, ..
                } => {
                    self.list(then);
                    self.list(otherwise);
                }
                _ => {}
            }
        }
        self.path.pop();
    }

    fn used(home: &mut Option<Home>, path: &[(usize, usize)], write: bool) {
        let Some(h) = home else {
            let (list, at) = *path.last().expect("in a list");
            *home = Some(Home {
                path: path.to_vec(),
                list,
                first: at,
                last: at,
                set_first: write,
            });
            return;
        };
        // The lists both are in: the last of them is the home, and what was used
        // deeper than it is used in the instruction the way there goes through.
        let common = (h.path.iter().zip(path))
            .take_while(|(a, b)| a.0 == b.0)
            .count();
        let (list, at) = path[common - 1];
        if common < h.path.len() {
            h.set_first = false;
            h.first = h.path[common - 1].1;
            h.path.truncate(common);
            h.list = list;
        }
        h.last = at;
    }
}

/// The locals `i` writes itself.
fn results(i: &Inst) -> &[Local] {
    match i {
        Inst::Set(l, _) => std::slice::from_ref(l),
        Inst::Call { results, .. }
        | Inst::HostCall { results, .. }
        | Inst::Conserved { results, .. }
        | Inst::HostOp { results, .. } => results,
        _ => &[],
    }
}

/// Numbers handed out along the walk [`Uses`] made.
struct Give<'a> {
    homes: Vec<Option<Home>>,
    types: &'a [ValTy],
    map: Vec<Option<Local>>,
    locals: Vec<ValTy>,
    /// The numbers not in use here, by type.
    free: BTreeMap<u8, Vec<Local>>,
    /// The locals whose use starts at an instruction of a list.
    starts: BTreeMap<(usize, usize), Vec<usize>>,
    lists: usize,
}

impl Give<'_> {
    fn list(&mut self, body: &[Inst]) {
        let list = self.lists;
        self.lists += 1;
        // In use here, by the instruction that uses each last.
        let mut ends: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (k, i) in body.iter().enumerate() {
            for l in self.starts.remove(&(list, k)).unwrap_or_default() {
                let ty = self.types[l];
                let free = self.free.entry(ty as u8).or_default().pop();
                let at = free.unwrap_or_else(|| {
                    self.locals.push(ty);
                    Local(self.locals.len() as u32 - 1)
                });
                self.map[l] = Some(at);
                let last = self.homes[l].as_ref().expect("it is used").last;
                ends.entry(last).or_default().push(l);
            }
            match i {
                Inst::Block(b) | Inst::Loop(b) => self.list(b),
                Inst::If {
                    then, otherwise, ..
                } => {
                    self.list(then);
                    self.list(otherwise);
                }
                _ => {}
            }
            for l in ends.remove(&k).unwrap_or_default() {
                let at = self.map[l].expect("given above");
                self.free.entry(self.types[l] as u8).or_default().push(at);
            }
        }
    }
}

/// The comparison that is true exactly when `op` on integers is false.
fn opposite(op: BinOp) -> Option<BinOp> {
    use BinOp::*;
    Some(match op {
        Eq => Ne,
        Ne => Eq,
        LtS => GeS,
        GeS => LtS,
        LeS => GtS,
        GtS => LeS,
        LtU => GeU,
        GeU => LtU,
        _ => return None,
    })
}

/// `c = a < b; t = eqz c` with `c` read nowhere else is `t = a >= b` (a `while`'s
/// test, `if !(…)`): one operator less each time it runs. Integers only: a float
/// comparison with a NaN is false both ways. Gives whether any changed; the first
/// set, unread now, goes with the next [`dead_sets`].
fn negate_compares(body: &mut [Inst], counts: &[u32]) -> bool {
    let mut changed = false;
    for k in 0..body.len() {
        match &mut body[k] {
            Inst::Block(b) | Inst::Loop(b) => changed |= negate_compares(b, counts),
            Inst::If {
                then, otherwise, ..
            } => {
                changed |= negate_compares(then, counts);
                changed |= negate_compares(otherwise, counts);
            }
            _ => {}
        }
        if k == 0 {
            continue;
        }
        let (before, after) = body.split_at_mut(k);
        let (Inst::Set(c, Expr::Bin(op, ty, a, b)), Inst::Set(_, e)) =
            (&before[k - 1], &mut after[0])
        else {
            continue;
        };
        let Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(read)) = e else {
            continue;
        };
        if read != c
            || counts[c.0 as usize] != 1
            || !matches!(ty, ValTy::I32 | ValTy::I64)
            || a == &Operand::Local(*c)
            || b == &Operand::Local(*c)
        {
            continue;
        }
        let Some(neg) = opposite(*op) else { continue };
        *e = Expr::Bin(neg, *ty, a.clone(), b.clone());
        changed = true;
    }
    changed
}

/// The deepest nesting of `body`, counting `body` itself as 1; at most one past
/// [`MAX_DEPTH`] (the walk stops there).
pub fn depth(body: &[Inst]) -> usize {
    let mut max = 0;
    let mut todo: Vec<(&[Inst], usize)> = vec![(body, 1)];
    while let Some((list, d)) = todo.pop() {
        max = max.max(d);
        if max > MAX_DEPTH {
            return max;
        }
        for i in list {
            match i {
                Inst::Block(b) | Inst::Loop(b) => todo.push((b, d + 1)),
                Inst::If {
                    then, otherwise, ..
                } => {
                    todo.push((then, d + 1));
                    todo.push((otherwise, d + 1));
                }
                _ => {}
            }
        }
    }
    max
}

/// What is known at a point of a body: for each local known, the constant it holds
/// or the local it is a copy of (which holds its own value: never another copy); the
/// facts between `i64` values that hold; and for an `i32` local, the facts that hold
/// whenever it is nonzero and whenever it is zero (a comparison's result, its
/// negation, a short-circuit `&&`'s flag).
#[derive(Clone, Debug, Default, PartialEq)]
struct Env {
    vals: BTreeMap<u32, Operand>,
    facts: BTreeSet<Fact>,
    when: BTreeMap<u32, When>,
}

/// The facts that hold when a flag is nonzero (`yes`) and when it is zero (`no`).
#[derive(Clone, Debug, Default, PartialEq)]
struct When {
    yes: BTreeSet<Fact>,
    no: BTreeSet<Fact>,
}

/// An `i64` value a fact is about: a local's, or a constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Term {
    L(u32),
    K(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rel {
    Lt,
    Le,
    Eq,
    Ne,
}

/// `a rel b`, signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Fact {
    a: Term,
    rel: Rel,
    b: Term,
}

/// How many facts a point keeps, and a flag: dropping one is always sound, and
/// the bound keeps the walk linear in practice.
const MOST_FACTS: usize = 32;
const MOST_WHEN: usize = 8;
const MOST_FLAGS: usize = 64;

impl Fact {
    /// `x op y` of `i64` operands as a fact, when it is a comparison.
    fn of(op: BinOp, x: &Operand, y: &Operand) -> Option<Fact> {
        let t = |o: &Operand| match o {
            Operand::Local(l) => Some(Term::L(l.0)),
            Operand::I64(n) => Some(Term::K(*n)),
            _ => None,
        };
        let (x, y) = (t(x)?, t(y)?);
        let f = |a, rel, b| Fact { a, rel, b };
        Some(match op {
            BinOp::LtS => f(x, Rel::Lt, y),
            BinOp::GtS => f(y, Rel::Lt, x),
            BinOp::LeS => f(x, Rel::Le, y),
            BinOp::GeS => f(y, Rel::Le, x),
            BinOp::Eq => f(x, Rel::Eq, y),
            BinOp::Ne => f(x, Rel::Ne, y),
            _ => return None,
        })
    }

    fn not(self) -> Fact {
        match self.rel {
            Rel::Lt => Fact {
                a: self.b,
                rel: Rel::Le,
                b: self.a,
            },
            Rel::Le => Fact {
                a: self.b,
                rel: Rel::Lt,
                b: self.a,
            },
            Rel::Eq => Fact {
                rel: Rel::Ne,
                ..self
            },
            Rel::Ne => Fact {
                rel: Rel::Eq,
                ..self
            },
        }
    }

    fn mentions(&self, l: u32) -> bool {
        self.a == Term::L(l) || self.b == Term::L(l)
    }
}

fn capped(mut set: BTreeSet<Fact>, most: usize) -> BTreeSet<Fact> {
    while set.len() > most {
        set.pop_last();
    }
    set
}

impl Env {
    /// What a read of `o` can be replaced by.
    fn subst(&self, o: Operand) -> Operand {
        match o {
            Operand::Local(l) => self.vals.get(&l.0).cloned().unwrap_or(o),
            o => o,
        }
    }

    /// `l` is written: what was known of it, every copy of it and every fact about
    /// it no longer hold.
    fn kill(&mut self, l: Local) {
        self.vals.remove(&l.0);
        let copy = Operand::Local(l);
        self.vals.retain(|_, v| *v != copy);
        if self.facts.iter().any(|f| f.mentions(l.0)) {
            self.facts.retain(|f| !f.mentions(l.0));
        }
        self.when.remove(&l.0);
        for w in self.when.values_mut() {
            w.yes.retain(|f| !f.mentions(l.0));
            w.no.retain(|f| !f.mentions(l.0));
        }
        self.when
            .retain(|_, w| !w.yes.is_empty() || !w.no.is_empty());
    }

    /// `l` was just set to `e`.
    fn learn(&mut self, l: Local, e: &Expr) {
        match e {
            Expr::Op(o) => {
                match o {
                    Operand::Local(x) if *x != l => {
                        self.vals.insert(l.0, o.clone());
                        if let Some(w) = self.when.get(&x.0).cloned() {
                            self.when.insert(l.0, w);
                        }
                    }
                    Operand::I32(_)
                    | Operand::I64(_)
                    | Operand::F64(_)
                    | Operand::F32(_)
                    | Operand::Data(_) => {
                        self.vals.insert(l.0, o.clone());
                    }
                    _ => {}
                }
                return;
            }
            Expr::Bin(op, ValTy::I64, x, y) => {
                if let Some(f) = Fact::of(*op, x, y)
                    && !f.mentions(l.0)
                {
                    let w = When {
                        yes: BTreeSet::from([f]),
                        no: BTreeSet::from([f.not()]),
                    };
                    self.when.insert(l.0, w);
                }
            }
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(d)) => {
                if let Some(w) = self.when.get(&d.0).cloned() {
                    let w = When {
                        yes: w.no,
                        no: w.yes,
                    };
                    self.when.insert(l.0, w);
                }
            }
            Expr::Bin(BinOp::And, ValTy::I32, Operand::Local(p), Operand::Local(q)) => {
                // Bits in common: both are nonzero.
                let mut yes = BTreeSet::new();
                for x in [p, q] {
                    if let Some(w) = self.when.get(&x.0) {
                        yes.extend(w.yes.iter().copied());
                    }
                }
                yes.retain(|f| !f.mentions(l.0));
                if !yes.is_empty() {
                    let yes = capped(yes, MOST_WHEN);
                    self.when.insert(
                        l.0,
                        When {
                            yes,
                            no: BTreeSet::new(),
                        },
                    );
                }
            }
            _ => {}
        }
        self.cap_flags();
    }

    /// Keep at most [`MOST_FLAGS`] flags' facts, the latest (locals are numbered
    /// as they are made).
    fn cap_flags(&mut self) {
        while self.when.len() > MOST_FLAGS {
            self.when.pop_first();
        }
    }

    /// A branch on `cond` is taken (`truth`) or not: what that says.
    fn assume(&mut self, cond: &Operand, truth: bool) {
        let Operand::Local(c) = cond else { return };
        if let Some(w) = self.when.get(&c.0) {
            let add = if truth { &w.yes } else { &w.no };
            let add: Vec<Fact> = add.iter().copied().collect();
            self.facts.extend(add);
            self.facts = capped(std::mem::take(&mut self.facts), MOST_FACTS);
        }
        if !truth {
            self.vals.insert(c.0, Operand::I32(0));
        }
    }

    /// The least and the greatest value `t` can have, from the facts (one step:
    /// a fact against another local bounds by that local's type).
    fn bounds(&self, t: Term) -> (i128, i128) {
        let (min, max) = (i128::from(i64::MIN), i128::from(i64::MAX));
        let of = |u: Term| match u {
            Term::K(n) => (i128::from(n), i128::from(n)),
            Term::L(_) => (min, max),
        };
        if let Term::K(_) = t {
            return of(t);
        }
        let (mut lo, mut hi) = (min, max);
        for f in &self.facts {
            if f.a == t {
                let (bl, bh) = of(f.b);
                match f.rel {
                    Rel::Lt => hi = hi.min(bh - 1),
                    Rel::Le => hi = hi.min(bh),
                    Rel::Eq => {
                        lo = lo.max(bl);
                        hi = hi.min(bh);
                    }
                    Rel::Ne => {}
                }
            }
            if f.b == t {
                let (al, ah) = of(f.a);
                match f.rel {
                    Rel::Lt => lo = lo.max(al + 1),
                    Rel::Le => lo = lo.max(al),
                    Rel::Eq => {
                        lo = lo.max(al);
                        hi = hi.min(ah);
                    }
                    Rel::Ne => {}
                }
            }
        }
        (lo, hi)
    }

    /// What the facts say of the `i64` comparison `x op y`, when they decide it.
    fn decide(&self, op: BinOp, x: &Operand, y: &Operand) -> Option<bool> {
        let f = Fact::of(op, x, y)?;
        if self.facts.contains(&f) {
            return Some(true);
        }
        if self.facts.contains(&f.not()) {
            return Some(false);
        }
        let ((al, ah), (bl, bh)) = (self.bounds(f.a), self.bounds(f.b));
        let apart = ah < bl || al > bh;
        match f.rel {
            Rel::Lt if ah < bl => Some(true),
            Rel::Lt if al >= bh => Some(false),
            Rel::Le if ah <= bl => Some(true),
            Rel::Le if al > bh => Some(false),
            Rel::Eq if apart => Some(false),
            Rel::Ne if apart => Some(true),
            _ => None,
        }
    }

    /// Every local in `written` may change: forget them, their copies and the facts
    /// about them.
    fn forget(&mut self, written: &BTreeSet<u32>) {
        self.vals.retain(|k, v| {
            !written.contains(k) && !matches!(v, Operand::Local(x) if written.contains(&x.0))
        });
        let about = |f: &Fact| written.iter().any(|w| f.mentions(*w));
        self.facts.retain(|f| !about(f));
        self.when.retain(|k, _| !written.contains(k));
        for w in self.when.values_mut() {
            w.yes.retain(|f| !about(f));
            w.no.retain(|f| !about(f));
        }
        self.when
            .retain(|_, w| !w.yes.is_empty() || !w.no.is_empty());
    }

    /// What holds whenever flag `k` is nonzero (`truth`) or zero on this path:
    /// `None` when this path knows it is never so.
    fn holds_when(&self, k: u32, truth: bool) -> Option<BTreeSet<Fact>> {
        match (self.vals.get(&k), truth) {
            (Some(Operand::I32(0)), true) => return None,
            (Some(Operand::I32(n)), false) if *n != 0 => return None,
            _ => {}
        }
        let mut set = self.facts.clone();
        if let Some(w) = self.when.get(&k) {
            set.extend(if truth { &w.yes } else { &w.no }.iter().copied());
        }
        Some(set)
    }
}

/// Two paths meet: what both know. `None` is a point no path reaches. A flag that
/// one path knows is zero says, when nonzero, what the other path says it does:
/// `while i < n && more { … }` sets its flag twice, and only the path on which
/// `i < n` held can leave it nonzero.
fn meet(a: Option<Env>, b: Option<Env>) -> Option<Env> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(mut a), Some(b)) => {
            let both = |x: Option<BTreeSet<Fact>>, y: Option<BTreeSet<Fact>>| match (x, y) {
                (None, z) | (z, None) => z.unwrap_or_default(),
                (Some(x), Some(y)) => x.intersection(&y).copied().collect(),
            };
            let flags: BTreeSet<u32> = a.when.keys().chain(b.when.keys()).copied().collect();
            let facts: BTreeSet<Fact> = a.facts.intersection(&b.facts).copied().collect();
            let mut when = BTreeMap::new();
            for k in flags {
                let mut yes = both(a.holds_when(k, true), b.holds_when(k, true));
                let mut no = both(a.holds_when(k, false), b.holds_when(k, false));
                yes.retain(|f| !facts.contains(f));
                no.retain(|f| !facts.contains(f));
                if !yes.is_empty() || !no.is_empty() {
                    let (yes, no) = (capped(yes, MOST_WHEN), capped(no, MOST_WHEN));
                    when.insert(k, When { yes, no });
                }
            }
            a.vals.retain(|k, v| b.vals.get(k) == Some(v));
            a.facts = facts;
            a.when = when;
            Some(a)
        }
    }
}

/// A block, `if` or loop being walked: where its branches go, and for a block or an
/// `if` what the paths that branch out of it know (`None`: none has yet).
struct Label {
    is_loop: bool,
    exits: Option<Env>,
}

struct Fold {
    /// The labels around the instruction in hand, innermost last.
    labels: Vec<Label>,
}

impl Fold {
    fn list(&mut self, body: Vec<Inst>, st: &mut Option<Env>) -> Vec<Inst> {
        let mut out = Vec::with_capacity(body.len());
        for i in body {
            if out.last().is_some_and(ends) {
                break;
            }
            self.inst(i, st, &mut out);
        }
        out
    }

    /// A branch to the `depth`-th label out: what this path knows goes with it.
    fn branch(&mut self, depth: u32, st: &Option<Env>) {
        let n = self.labels.len();
        // A branch past the outermost label leaves the function.
        let Some(label) = (depth as usize)
            .checked_add(1)
            .and_then(|d| n.checked_sub(d))
            .map(|i| &mut self.labels[i])
        else {
            return;
        };
        if !label.is_loop {
            label.exits = meet(label.exits.take(), st.clone());
        }
    }

    fn inst(&mut self, i: Inst, st: &mut Option<Env>, out: &mut Vec<Inst>) {
        let s = |st: &Option<Env>, o: Operand| match st {
            Some(env) => env.subst(o),
            None => o,
        };
        match i {
            Inst::Set(l, e) => {
                let mut e = fold(subst_expr(e, st));
                // A comparison the facts decide (`i + 1`'s check where `i < n`).
                if let (Some(env), Expr::Bin(op, ValTy::I64, x, y)) = (st.as_ref(), &e)
                    && let Some(v) = env.decide(*op, x, y)
                {
                    e = Expr::Op(Operand::I32(i32::from(v)));
                }
                if e == Expr::Op(Operand::Local(l)) {
                    return;
                }
                if let Some(env) = st {
                    env.kill(l);
                    env.learn(l, &e);
                }
                out.push(Inst::Set(l, e));
            }
            Inst::Block(b) => {
                self.labels.push(Label {
                    is_loop: false,
                    exits: None,
                });
                let mut body = self.list(b, st);
                drop_last_exit(&mut body);
                let label = self.labels.pop().expect("pushed above");
                *st = meet(st.take(), label.exits);
                emit_block(out, body);
            }
            Inst::Loop(b) => {
                if let Some(env) = st {
                    let mut written = BTreeSet::new();
                    writes(&b, &mut written);
                    env.forget(&written);
                }
                self.labels.push(Label {
                    is_loop: true,
                    exits: None,
                });
                let body = self.list(b, st);
                self.labels.pop();
                if !body.is_empty() {
                    out.push(Inst::Loop(body));
                }
            }
            Inst::If {
                cond,
                then,
                otherwise,
            } => {
                let cond = s(st, cond);
                if let Some(taken) = truth(&cond) {
                    let body = if taken { then } else { otherwise };
                    return self.inst(Inst::Block(body), st, out);
                }
                self.labels.push(Label {
                    is_loop: false,
                    exits: None,
                });
                let mut st_then = st.clone();
                if let Some(env) = &mut st_then {
                    env.assume(&cond, true);
                }
                let mut then = self.list(then, &mut st_then);
                drop_last_exit(&mut then);
                let mut st_else = st.take();
                if let Some(env) = &mut st_else {
                    env.assume(&cond, false);
                }
                let mut otherwise = self.list(otherwise, &mut st_else);
                drop_last_exit(&mut otherwise);
                let label = self.labels.pop().expect("pushed above");
                *st = meet(meet(st_then, st_else), label.exits);
                if !then.is_empty() || !otherwise.is_empty() {
                    out.push(Inst::If {
                        cond,
                        then,
                        otherwise,
                    });
                }
            }
            Inst::Br(d) => {
                self.branch(d, st);
                *st = None;
                out.push(Inst::Br(d));
            }
            Inst::BrIf(c, d) => {
                let c = s(st, c);
                match truth(&c) {
                    Some(true) => {
                        self.branch(d, st);
                        *st = None;
                        out.push(Inst::Br(d));
                    }
                    Some(false) => {}
                    None => {
                        let mut taken = st.clone();
                        if let Some(env) = &mut taken {
                            env.assume(&c, true);
                        }
                        self.branch(d, &taken);
                        if let Some(env) = st {
                            env.assume(&c, false);
                        }
                        out.push(Inst::BrIf(c, d));
                    }
                }
            }
            Inst::Return(vals) => {
                let vals = vals.into_iter().map(|v| s(st, v)).collect();
                *st = None;
                out.push(Inst::Return(vals));
            }
            Inst::Trap => {
                *st = None;
                out.push(Inst::Trap);
            }
            Inst::Fault {
                site,
                reason,
                subject,
                text,
            } => {
                let subject = subject.map(|o| s(st, o));
                let text = text.map(|[a, b]| [s(st, a), s(st, b)]);
                *st = None;
                out.push(Inst::Fault {
                    site,
                    reason,
                    subject,
                    text,
                });
            }
            Inst::Pos(p) => out.push(Inst::Pos(p)),
            Inst::SetGlobal(g, o) => out.push(Inst::SetGlobal(g, s(st, o))),
            Inst::Store {
                ty,
                addr,
                offset,
                value,
            } => out.push(Inst::Store {
                ty,
                addr: s(st, addr),
                offset,
                value: s(st, value),
            }),
            Inst::Copy { dst, src, len } => out.push(Inst::Copy {
                dst: s(st, dst),
                src: s(st, src),
                len: s(st, len),
            }),
            Inst::Zero { dst, len } => out.push(Inst::Zero {
                dst: s(st, dst),
                len: s(st, len),
            }),
            Inst::Call {
                callee,
                args,
                results,
            } => {
                let args = args.into_iter().map(|a| s(st, a)).collect();
                kill_all(st, &results);
                out.push(Inst::Call {
                    callee,
                    args,
                    results,
                });
            }
            Inst::HostCall {
                binding,
                args,
                results,
            } => {
                let args = args.into_iter().map(|a| s(st, a)).collect();
                kill_all(st, &results);
                out.push(Inst::HostCall {
                    binding,
                    args,
                    results,
                });
            }
            Inst::Conserved { op, args, results } => {
                let args = args.into_iter().map(|a| s(st, a)).collect();
                kill_all(st, &results);
                out.push(Inst::Conserved { op, args, results });
            }
            Inst::HostOp { op, args, results } => {
                let args = args.into_iter().map(|a| s(st, a)).collect();
                kill_all(st, &results);
                out.push(Inst::HostOp { op, args, results });
            }
            Inst::Emit {
                unit,
                event,
                public,
                subject,
                args,
            } => {
                let subject = s(st, subject);
                let args = args.into_iter().map(|a| s(st, a)).collect();
                out.push(Inst::Emit {
                    unit,
                    event,
                    public,
                    subject,
                    args,
                });
            }
            Inst::RunBegin => out.push(Inst::RunBegin),
            Inst::RunEnd { ok } => out.push(Inst::RunEnd { ok: s(st, ok) }),
        }
    }
}

fn kill_all(st: &mut Option<Env>, results: &[Local]) {
    if let Some(env) = st {
        for r in results {
            env.kill(*r);
        }
    }
}

/// A block's or an `if` branch's last instruction, when it is `br 0`: it branches
/// to where the code goes next anyway (an inlined body's `return` leaves one), and
/// costs a unit of fuel and keeps the block from being spliced.
fn drop_last_exit(body: &mut Vec<Inst>) {
    if matches!(body.last(), Some(Inst::Br(0))) {
        body.pop();
    }
}

/// Whether `i` ends its list: nothing after it in the list runs. A fault does: every
/// backend makes it a trap, or (client code) a return.
fn ends(i: &Inst) -> bool {
    matches!(
        i,
        Inst::Br(_) | Inst::Return(_) | Inst::Trap | Inst::Fault { .. }
    )
}

/// A constant condition's truth.
fn truth(o: &Operand) -> Option<bool> {
    match o {
        Operand::I32(n) => Some(*n != 0),
        Operand::I64(n) => Some(*n != 0),
        _ => None,
    }
}

/// A block's body onto `out`: nothing when it is empty, its instructions in place of
/// the block when nothing branches to the block (a `block` costs no fuel, but the
/// backend keeps a value on the stack only within one list), else the block.
fn emit_block(out: &mut Vec<Inst>, mut body: Vec<Inst>) {
    if body.is_empty() {
        return;
    }
    if targets(&body, 0) {
        out.push(Inst::Block(body));
        return;
    }
    unwrap_branches(&mut body, 0);
    out.extend(body);
}

/// Whether a branch in `body`, which is `level` labels inside the block in question,
/// goes to that block.
fn targets(body: &[Inst], level: u32) -> bool {
    body.iter().any(|i| match i {
        Inst::Br(d) | Inst::BrIf(_, d) => *d == level,
        Inst::Block(b) | Inst::Loop(b) => targets(b, level + 1),
        Inst::If {
            then, otherwise, ..
        } => targets(then, level + 1) || targets(otherwise, level + 1),
        _ => false,
    })
}

/// The block around `body` (`level` labels out) is taken away: a branch past it
/// goes one label less far.
fn unwrap_branches(body: &mut [Inst], level: u32) {
    for i in body {
        match i {
            Inst::Br(d) | Inst::BrIf(_, d) if *d > level => *d -= 1,
            Inst::Block(b) | Inst::Loop(b) => unwrap_branches(b, level + 1),
            Inst::If {
                then, otherwise, ..
            } => {
                unwrap_branches(then, level + 1);
                unwrap_branches(otherwise, level + 1);
            }
            _ => {}
        }
    }
}

/// Every local `body` writes, at any depth.
fn writes(body: &[Inst], into: &mut BTreeSet<u32>) {
    for i in body {
        match i {
            Inst::Set(l, _) => {
                into.insert(l.0);
            }
            Inst::Call { results, .. }
            | Inst::HostCall { results, .. }
            | Inst::Conserved { results, .. }
            | Inst::HostOp { results, .. } => into.extend(results.iter().map(|r| r.0)),
            Inst::Block(b) | Inst::Loop(b) => writes(b, into),
            Inst::If {
                then, otherwise, ..
            } => {
                writes(then, into);
                writes(otherwise, into);
            }
            _ => {}
        }
    }
}

fn subst_expr(e: Expr, st: &Option<Env>) -> Expr {
    let Some(env) = st else { return e };
    match e {
        Expr::Op(a) => Expr::Op(env.subst(a)),
        Expr::Bin(op, ty, a, b) => Expr::Bin(op, ty, env.subst(a), env.subst(b)),
        Expr::Un(op, ty, a) => Expr::Un(op, ty, env.subst(a)),
        Expr::Load { ty, addr, offset } => Expr::Load {
            ty,
            addr: env.subst(addr),
            offset,
        },
        Expr::MemorySize => Expr::MemorySize,
        Expr::MemoryGrow(a) => Expr::MemoryGrow(env.subst(a)),
    }
}

/// `e` with what its constants decide worked out.
pub fn fold(e: Expr) -> Expr {
    match e {
        Expr::Bin(op, ty, a, b) => fold_bin(op, ty, a, b),
        Expr::Un(op, ty, a) => fold_un(op, ty, a),
        e => e,
    }
}

fn b32(x: bool) -> Operand {
    Operand::I32(i32::from(x))
}

/// An `i64` operation on constants, as wasm does it; `None` where it traps.
fn bin64(op: BinOp, a: i64, b: i64) -> Option<Operand> {
    use BinOp::*;
    let v = match op {
        Add => a.wrapping_add(b),
        Sub => a.wrapping_sub(b),
        Mul => a.wrapping_mul(b),
        DivS => {
            if b == 0 || (a == i64::MIN && b == -1) {
                return None;
            }
            a / b
        }
        RemS => {
            if b == 0 {
                return None;
            }
            a.wrapping_rem(b)
        }
        DivU => {
            if b == 0 {
                return None;
            }
            ((a as u64) / (b as u64)) as i64
        }
        RemU => {
            if b == 0 {
                return None;
            }
            ((a as u64) % (b as u64)) as i64
        }
        And => a & b,
        Or => a | b,
        Xor => a ^ b,
        Shl => a.wrapping_shl(b as u32),
        ShrS => a.wrapping_shr(b as u32),
        ShrU => (a as u64).wrapping_shr(b as u32) as i64,
        Eq => return Some(b32(a == b)),
        Ne => return Some(b32(a != b)),
        LtS => return Some(b32(a < b)),
        LeS => return Some(b32(a <= b)),
        GtS => return Some(b32(a > b)),
        GeS => return Some(b32(a >= b)),
        LtU => return Some(b32((a as u64) < (b as u64))),
        GeU => return Some(b32((a as u64) >= (b as u64))),
    };
    Some(Operand::I64(v))
}

/// An `i32` operation on constants, as wasm does it; `None` where it traps.
fn bin32(op: BinOp, a: i32, b: i32) -> Option<Operand> {
    use BinOp::*;
    let v = match op {
        Add => a.wrapping_add(b),
        Sub => a.wrapping_sub(b),
        Mul => a.wrapping_mul(b),
        DivS => {
            if b == 0 || (a == i32::MIN && b == -1) {
                return None;
            }
            a / b
        }
        RemS => {
            if b == 0 {
                return None;
            }
            a.wrapping_rem(b)
        }
        DivU => {
            if b == 0 {
                return None;
            }
            ((a as u32) / (b as u32)) as i32
        }
        RemU => {
            if b == 0 {
                return None;
            }
            ((a as u32) % (b as u32)) as i32
        }
        And => a & b,
        Or => a | b,
        Xor => a ^ b,
        Shl => a.wrapping_shl(b as u32),
        ShrS => a.wrapping_shr(b as u32),
        ShrU => (a as u32).wrapping_shr(b as u32) as i32,
        Eq => return Some(b32(a == b)),
        Ne => return Some(b32(a != b)),
        LtS => return Some(b32(a < b)),
        LeS => return Some(b32(a <= b)),
        GtS => return Some(b32(a > b)),
        GeS => return Some(b32(a >= b)),
        LtU => return Some(b32((a as u32) < (b as u32))),
        GeU => return Some(b32((a as u32) >= (b as u32))),
    };
    Some(Operand::I32(v))
}

/// An `f64` operation on constants; `None` where its value is a NaN (the engine's
/// NaN rewrite decides those bits) or the operation is not one floats have.
fn binf(op: BinOp, a: f64, b: f64) -> Option<Operand> {
    use BinOp::*;
    let v = match op {
        Add => a + b,
        Sub => a - b,
        Mul => a * b,
        DivS => a / b,
        Eq => return Some(b32(a == b)),
        Ne => return Some(b32(a != b)),
        LtS => return Some(b32(a < b)),
        LeS => return Some(b32(a <= b)),
        GtS => return Some(b32(a > b)),
        GeS => return Some(b32(a >= b)),
        _ => return None,
    };
    (!v.is_nan()).then(|| Operand::F64(v.to_bits()))
}

fn fold_bin(op: BinOp, ty: ValTy, a: Operand, b: Operand) -> Expr {
    let folded = match (ty, &a, &b) {
        (ValTy::I32, Operand::I32(x), Operand::I32(y)) => bin32(op, *x, *y),
        (ValTy::I64, Operand::I64(x), Operand::I64(y)) => bin64(op, *x, *y),
        (ValTy::F64, Operand::F64(x), Operand::F64(y)) => {
            binf(op, f64::from_bits(*x), f64::from_bits(*y))
        }
        _ => None,
    };
    if let Some(v) = folded {
        return Expr::Op(v);
    }
    // One constant: the identities that hold for every value of the other.
    let int = |o: &Operand| match (ty, o) {
        (ValTy::I32, Operand::I32(n)) => Some(i64::from(*n)),
        (ValTy::I64, Operand::I64(n)) => Some(*n),
        _ => None,
    };
    let of = |n: i64| match ty {
        ValTy::I32 => Operand::I32(n as i32),
        _ => Operand::I64(n),
    };
    if !matches!(ty, ValTy::I32 | ValTy::I64) {
        return Expr::Bin(op, ty, a, b);
    }
    let bits: i64 = if ty == ValTy::I32 { 32 } else { 64 };
    let (ca, cb) = (int(&a), int(&b));
    use BinOp::*;
    let same = match op {
        Add if cb == Some(0) => Some(a.clone()),
        Add if ca == Some(0) => Some(b.clone()),
        Sub if cb == Some(0) => Some(a.clone()),
        Mul if cb == Some(1) => Some(a.clone()),
        Mul if ca == Some(1) => Some(b.clone()),
        Mul if ca == Some(0) || cb == Some(0) => Some(of(0)),
        And if ca == Some(0) || cb == Some(0) => Some(of(0)),
        And if cb == Some(-1) => Some(a.clone()),
        And if ca == Some(-1) => Some(b.clone()),
        Or if cb == Some(0) => Some(a.clone()),
        Or if ca == Some(0) => Some(b.clone()),
        Or if ca == Some(-1) || cb == Some(-1) => Some(of(-1)),
        Xor if cb == Some(0) => Some(a.clone()),
        Xor if ca == Some(0) => Some(b.clone()),
        Shl | ShrS | ShrU if cb.is_some_and(|n| n & (bits - 1) == 0) => Some(a.clone()),
        Shl | ShrS | ShrU if ca == Some(0) => Some(of(0)),
        DivS | DivU if cb == Some(1) => Some(a.clone()),
        _ => None,
    };
    match same {
        Some(o) => Expr::Op(o),
        None => Expr::Bin(op, ty, a, b),
    }
}

fn fold_un(op: UnOp, ty: ValTy, a: Operand) -> Expr {
    const SIGN: u64 = 1 << 63;
    let v = match (op, &a) {
        (UnOp::Eqz, Operand::I32(n)) => Some(b32(*n == 0)),
        (UnOp::Eqz, Operand::I64(n)) => Some(b32(*n == 0)),
        (UnOp::Wrap, Operand::I64(n)) => Some(Operand::I32(*n as i32)),
        (UnOp::ExtendU, Operand::I32(n)) => Some(Operand::I64(i64::from(*n as u32))),
        (UnOp::ExtendS, Operand::I32(n)) => Some(Operand::I64(i64::from(*n))),
        (UnOp::FNeg, Operand::F64(bits)) if !f64::from_bits(*bits).is_nan() => {
            Some(Operand::F64(bits ^ SIGN))
        }
        (UnOp::I64ToF64, Operand::I64(n)) => Some(Operand::F64((*n as f64).to_bits())),
        _ => None,
    };
    match v {
        Some(o) => Expr::Op(o),
        None => Expr::Un(op, ty, a),
    }
}

/// Whether working out `e` can be left undone: it has no effect and cannot trap.
/// A load counts: lowered code loads only what it laid out.
fn pure(e: &Expr) -> bool {
    match e {
        Expr::Op(_) | Expr::Un(..) | Expr::Load { .. } | Expr::MemorySize => true,
        Expr::MemoryGrow(_) => false,
        Expr::Bin(op, ty, _, b) => match (op, ty) {
            (BinOp::DivS | BinOp::RemS | BinOp::DivU | BinOp::RemU, ValTy::I32 | ValTy::I64) => {
                // A constant divisor other than 0 and -1 cannot trap.
                matches!(b, Operand::I32(n) if *n != 0 && *n != -1)
                    || matches!(b, Operand::I64(n) if *n != 0 && *n != -1)
            }
            _ => true,
        },
    }
}

/// Each operand `i` reads itself (not those of instructions inside it).
pub fn operands<'i>(i: &'i Inst, each: &mut dyn FnMut(&'i Operand)) {
    match i {
        Inst::Set(_, e) => match e {
            Expr::Op(a) | Expr::Un(_, _, a) | Expr::MemoryGrow(a) => each(a),
            Expr::Bin(_, _, a, b) => {
                each(a);
                each(b);
            }
            Expr::Load { addr, .. } => each(addr),
            Expr::MemorySize => {}
        },
        Inst::SetGlobal(_, o) | Inst::BrIf(o, _) => each(o),
        Inst::Store { addr, value, .. } => {
            each(addr);
            each(value);
        }
        Inst::Copy { dst, src, len } => {
            each(dst);
            each(src);
            each(len);
        }
        Inst::Zero { dst, len } => {
            each(dst);
            each(len);
        }
        Inst::Call { args, .. }
        | Inst::HostCall { args, .. }
        | Inst::Conserved { args, .. }
        | Inst::HostOp { args, .. } => args.iter().for_each(each),
        Inst::If { cond, .. } => each(cond),
        Inst::Return(vals) => vals.iter().for_each(each),
        Inst::Fault { subject, text, .. } => {
            subject.iter().for_each(&mut *each);
            text.iter().flatten().for_each(each);
        }
        Inst::Emit { subject, args, .. } => {
            each(subject);
            args.iter().for_each(each);
        }
        Inst::RunEnd { ok } => each(ok),
        Inst::Block(_)
        | Inst::Loop(_)
        | Inst::Br(_)
        | Inst::Trap
        | Inst::Pos(_)
        | Inst::RunBegin => {}
    }
}

/// How many times each local is read in `body`.
fn reads(body: &[Inst], into: &mut [u32]) {
    for i in body {
        operands(i, &mut |o| {
            if let Operand::Local(l) = o {
                into[l.0 as usize] += 1;
            }
        });
        match i {
            Inst::Block(b) | Inst::Loop(b) => reads(b, into),
            Inst::If {
                then, otherwise, ..
            } => {
                reads(then, into);
                reads(otherwise, into);
            }
            _ => {}
        }
    }
}

/// Take out every `set` of a local nothing reads whose value is [`pure`], until none
/// is left; then the blocks, loops and `if`s left empty.
fn dead_sets(f: &mut Function) {
    loop {
        let mut counts = vec![0u32; f.locals.len()];
        reads(&f.body, &mut counts);
        let mut gone = false;
        drop_unread(&mut f.body, &counts, &mut gone);
        if !gone {
            return;
        }
    }
}

fn drop_unread(body: &mut Vec<Inst>, counts: &[u32], gone: &mut bool) {
    body.retain_mut(|i| match i {
        Inst::Set(l, e) if counts[l.0 as usize] == 0 && pure(e) => {
            *gone = true;
            false
        }
        Inst::Block(b) | Inst::Loop(b) => {
            drop_unread(b, counts, gone);
            !b.is_empty()
        }
        Inst::If {
            then, otherwise, ..
        } => {
            drop_unread(then, counts, gone);
            drop_unread(otherwise, counts, gone);
            !then.is_empty() || !otherwise.is_empty()
        }
        _ => true,
    });
}

/// The most instructions (counting those inside others) a function may have to be
/// inlined: struct methods and helpers of a line or two, not bodies whose copies
/// would grow a module more than their calls cost.
pub const INLINE_MOST: usize = 12;

/// Inline the calls of small functions (fix 4 of perf-opt-1): in each function
/// named by `into`, a call of a function named by `from` that is small
/// ([`INLINE_MOST`]), has no loop and calls nothing in `from` (so inlining ends,
/// and nothing recursive is inlined) becomes its body, in a block: its locals are
/// new locals of the caller, its parameters set from the call's arguments, and each
/// `return` sets the call's results and leaves the block. After the block, the
/// caller's line row in effect at the call stands again, so the code after it keeps
/// its line; the inlined body keeps the callee's rows and fault sites, so a fault in
/// it is said at the callee's line as before. Each caller changed is folded again
/// ([`function`]). The callees stay in the module (other callers, exports, the
/// debug section's records). Run on a whole module, after the host instructions are
/// lowered. Gives how many callers changed.
pub fn inline(m: &mut crate::Module, from: &BTreeSet<String>, into: &BTreeSet<String>) -> usize {
    if !enabled() {
        return 0;
    }
    let small: BTreeMap<String, Function> = m
        .functions
        .iter()
        .filter(|f| from.contains(&f.name))
        .filter(|f| size(&f.body) <= INLINE_MOST && !loops(&f.body) && !calls_any(&f.body, from))
        .map(|f| (f.name.clone(), f.clone()))
        .collect();
    if small.is_empty() {
        return 0;
    }
    let mut changed = 0;
    for f in &mut m.functions {
        if !into.contains(&f.name) || small.contains_key(&f.name) || depth(&f.body) >= MAX_DEPTH {
            continue;
        }
        let body = std::mem::take(&mut f.body);
        let mut cx = Inliner {
            small: &small,
            locals: &mut f.locals,
            pos: None,
            count: 0,
        };
        f.body = cx.list(body);
        if cx.count > 0 {
            changed += 1;
            function(f);
        }
    }
    changed
}

/// How many instructions `body` has, counting those inside others.
fn size(body: &[Inst]) -> usize {
    body.iter()
        .map(|i| {
            1 + match i {
                Inst::Block(b) | Inst::Loop(b) => size(b),
                Inst::If {
                    then, otherwise, ..
                } => size(then) + size(otherwise),
                _ => 0,
            }
        })
        .sum()
}

fn loops(body: &[Inst]) -> bool {
    body.iter().any(|i| match i {
        Inst::Loop(_) => true,
        Inst::Block(b) => loops(b),
        Inst::If {
            then, otherwise, ..
        } => loops(then) || loops(otherwise),
        _ => false,
    })
}

fn calls_any(body: &[Inst], names: &BTreeSet<String>) -> bool {
    body.iter().any(|i| match i {
        Inst::Call {
            callee: crate::Callee::Func(name),
            ..
        } => names.contains(name),
        Inst::Block(b) | Inst::Loop(b) => calls_any(b, names),
        Inst::If {
            then, otherwise, ..
        } => calls_any(then, names) || calls_any(otherwise, names),
        _ => false,
    })
}

struct Inliner<'a> {
    small: &'a BTreeMap<String, Function>,
    locals: &'a mut Vec<ValTy>,
    /// The caller's line row in effect here.
    pos: Option<crate::SrcPos>,
    count: usize,
}

impl Inliner<'_> {
    fn list(&mut self, body: Vec<Inst>) -> Vec<Inst> {
        let mut out = Vec::with_capacity(body.len());
        for i in body {
            match i {
                Inst::Pos(p) => {
                    self.pos = Some(p);
                    out.push(Inst::Pos(p));
                }
                Inst::Block(b) => out.push(Inst::Block(self.list(b))),
                Inst::Loop(b) => out.push(Inst::Loop(self.list(b))),
                Inst::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    let then = self.list(then);
                    let otherwise = self.list(otherwise);
                    out.push(Inst::If {
                        cond,
                        then,
                        otherwise,
                    });
                }
                Inst::Call {
                    callee: crate::Callee::Func(name),
                    args,
                    results,
                } if self.small.contains_key(&name) => {
                    let g = &self.small[&name];
                    // The callee's locals, as new locals of the caller.
                    let map: Vec<Local> = g
                        .locals
                        .iter()
                        .map(|t| {
                            self.locals.push(*t);
                            Local(self.locals.len() as u32 - 1)
                        })
                        .collect();
                    for (p, a) in map.iter().zip(args) {
                        out.push(Inst::Set(*p, Expr::Op(a)));
                    }
                    let mut body = g.body.clone();
                    rename(&mut body, &map);
                    out.push(Inst::Block(returns_leave(body, &results, 0)));
                    if let Some(p) = self.pos {
                        out.push(Inst::Pos(p));
                    }
                    self.count += 1;
                }
                other => out.push(other),
            }
        }
        out
    }
}

/// An inlined body's `return v…` as the call's results set to `v…` and a branch out
/// of the block around the body, `level` labels out.
fn returns_leave(body: Vec<Inst>, results: &[Local], level: u32) -> Vec<Inst> {
    let mut out = Vec::with_capacity(body.len());
    for i in body {
        match i {
            Inst::Return(vals) => {
                for (r, v) in results.iter().zip(vals) {
                    out.push(Inst::Set(*r, Expr::Op(v)));
                }
                out.push(Inst::Br(level));
            }
            Inst::Block(b) => out.push(Inst::Block(returns_leave(b, results, level + 1))),
            Inst::Loop(b) => out.push(Inst::Loop(returns_leave(b, results, level + 1))),
            Inst::If {
                cond,
                then,
                otherwise,
            } => out.push(Inst::If {
                cond,
                then: returns_leave(then, results, level + 1),
                otherwise: returns_leave(otherwise, results, level + 1),
            }),
            other => out.push(other),
        }
    }
    out
}

/// Every local of `body` renamed by `map`.
fn rename(body: &mut [Inst], map: &[Local]) {
    let r = |l: &mut Local| *l = map[l.0 as usize];
    let o = |op: &mut Operand| {
        if let Operand::Local(l) = op {
            *l = map[l.0 as usize];
        }
    };
    for i in body {
        match i {
            Inst::Set(l, e) => {
                r(l);
                match e {
                    Expr::Op(a) | Expr::Un(_, _, a) | Expr::MemoryGrow(a) => o(a),
                    Expr::Bin(_, _, a, b) => {
                        o(a);
                        o(b);
                    }
                    Expr::Load { addr, .. } => o(addr),
                    Expr::MemorySize => {}
                }
            }
            Inst::SetGlobal(_, a) | Inst::BrIf(a, _) => o(a),
            Inst::Store { addr, value, .. } => {
                o(addr);
                o(value);
            }
            Inst::Copy { dst, src, len } => {
                o(dst);
                o(src);
                o(len);
            }
            Inst::Zero { dst, len } => {
                o(dst);
                o(len);
            }
            Inst::Call { args, results, .. }
            | Inst::HostCall { args, results, .. }
            | Inst::Conserved { args, results, .. }
            | Inst::HostOp { args, results, .. } => {
                args.iter_mut().for_each(o);
                results.iter_mut().for_each(r);
            }
            Inst::Block(b) | Inst::Loop(b) => rename(b, map),
            Inst::If {
                cond,
                then,
                otherwise,
            } => {
                o(cond);
                rename(then, map);
                rename(otherwise, map);
            }
            Inst::Return(vals) => vals.iter_mut().for_each(o),
            Inst::Fault { subject, text, .. } => {
                subject.iter_mut().for_each(o);
                text.iter_mut().flatten().for_each(o);
            }
            Inst::Emit { subject, args, .. } => {
                o(subject);
                args.iter_mut().for_each(o);
            }
            Inst::RunEnd { ok } => o(ok),
            Inst::Br(_) | Inst::Trap | Inst::Pos(_) | Inst::RunBegin => {}
        }
    }
}
