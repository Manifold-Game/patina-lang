//! Programs of several mods, and what they must print.
//!
//! [`program`] writes two to four mods (`m0`, `m1`, …), each one `pub actor` (`A0`,
//! `A1`, …) holding an `int` (`n`), in the program format of the toy's runners
//! ([`patina_toy::mods`]). A mod uses some of the mods before it, some of them
//! optionally, and an optional dependency may be left unloaded. The mods work
//! together the ways a data-only host carries:
//!
//! - **calls** into a dependency's `pub fn`, and reads of its `pub var`;
//! - **failures** across mods: a `pub fn` that `fail`s, handled with `??`, which undoes
//!   what the call did, in every mod it reached, and drops what it raised;
//! - **traits** offered across mods (`m0`'s `Tr`), found with `world.all(Tr)` in the
//!   order the mods were loaded;
//! - **`if mod`** of an optional dependency;
//! - **events** between mods: a mod's `pub event`, heard by its own handler inside the
//!   run and by its dependents' handlers after the outermost run.
//!
//! [`Program::expected`] is the model: the same program run in Rust as the language and
//! the toy say (docs/reference/modules.md, `patina_link::generic`'s events and calls),
//! giving the transcript the three runners must give.
//!
//! The generator keeps to what the model can say plainly. Every number stays in
//! `0..997` (no overflow, no negative `%`), so no run faults. A call never re-enters
//! a running mod (the host traps that): a mod calls only the mods before it, a trait's
//! `poke` calls no one, and `world.all(Tr)` is asked only in handlers, which are runs
//! of their own. No handler raises an event, nor calls a function that may, so every
//! event is heard a bounded number of times.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::rng::Rng;

mod model;

/// The modulus every number is kept under.
const M: i64 = 997;

/// A number in `0..997`.
#[derive(Clone, Debug)]
pub enum X {
    Lit(i64),
    /// The body's parameter, `p`: a function's, `poke`'s or an event handler's.
    Param,
    /// The mod's own `n`.
    N,
    /// A required dependency's `n`, read through its getter.
    DepN(usize),
    /// A `let` made earlier, by its number.
    Let(usize),
    /// `(a + b) % 997`
    Add(Box<X>, Box<X>),
    /// `a % 7`
    Mod7(Box<X>),
}

/// A condition.
#[derive(Clone, Debug)]
pub enum Cond {
    /// `a % 2 == 0`
    Even(X),
    /// `a > k`
    Gt(X, i64),
}

/// A statement.
#[derive(Clone, Debug)]
pub enum St {
    /// `n = (n + a) % 997`
    Bump(X),
    /// `print("m<k> p<id> {n}")`
    Print(usize),
    /// `let r<id> = a<dep>.f<f>(arg)`, with `?? or` when it fails; then `n` bumped by
    /// it.
    CallDep {
        id: usize,
        dep: usize,
        f: usize,
        arg: X,
        or: Option<i64>,
    },
    /// `let r<id> = f<f>(arg)`, with `?? or` when it fails; then `n` bumped by it.
    CallOwn {
        id: usize,
        f: usize,
        arg: X,
        or: Option<i64>,
    },
    If(Cond, Vec<St>, Vec<St>),
    /// `if c { fail .no }`
    Fail(Cond),
    /// `emit ev<k>(p: a)`
    Emit(X),
    /// `emit quiet<k>(p: a)`: an event of the actor's own that nothing hears.
    Quiet(X),
    /// `if mod m<j> { … }`
    IfMod(usize, Vec<St>),
    /// `for t in world.all(Tr) { let r<id> = t.poke(arg)  n = (n + r<id>) % 997 }`
    Pokes {
        id: usize,
        arg: X,
    },
}

/// A `pub fn f<i>(x: int) -> int`.
#[derive(Clone, Debug)]
pub struct Fun {
    pub fails: bool,
    pub body: Vec<St>,
    pub ret: X,
}

/// One mod.
#[derive(Clone, Debug)]
pub struct Mod {
    /// The mods it uses, each with whether it is optional.
    pub deps: BTreeMap<usize, bool>,
    pub unloaded: bool,
    /// `n`'s starting value.
    pub init: i64,
    /// Whether its actor has `pub event ev<k>(p: int)`.
    pub event: bool,
    /// Its actor's `poke`, when it offers `Tr`: its body and what it returns.
    pub poke: Option<(Vec<St>, X)>,
    pub fns: Vec<Fun>,
    pub start: Vec<St>,
    pub tick: Option<Vec<St>>,
    /// Its own handler of its event.
    pub own_hear: Option<Vec<St>>,
    /// Its handlers of its required dependencies' events.
    pub hears: Vec<(usize, Vec<St>)>,
}

/// A program of several mods, and how many ticks it runs before the last mod's
/// `report` is called.
#[derive(Clone, Debug)]
pub struct Program {
    pub mods: Vec<Mod>,
    pub ticks: u32,
}

impl Mod {
    fn required(&self) -> impl Iterator<Item = usize> + '_ {
        self.deps.iter().filter(|(_, o)| !**o).map(|(d, _)| *d)
    }
    fn optional(&self) -> impl Iterator<Item = usize> + '_ {
        self.deps.iter().filter(|(_, o)| **o).map(|(d, _)| *d)
    }
}

// ---- writing ----------------------------------------------------------------------

/// Mod `k`'s `report`, by its qualified name: every mod has one, giving its `n`, so a
/// test reads every loaded mod's state when the plan is done.
pub fn report(k: usize) -> String {
    format!("m{k}::A{k}.report")
}

fn x(e: &X) -> String {
    match e {
        X::Lit(n) => n.to_string(),
        X::Param => "p".into(),
        X::N => "n".into(),
        X::DepN(j) => format!("a{j}.n"),
        X::Let(id) => format!("r{id}"),
        X::Add(a, b) => format!("({} + {}) % {M}", x(a), x(b)),
        X::Mod7(a) => format!("{} % 7", x(a)),
    }
}

fn cond(c: &Cond) -> String {
    match c {
        Cond::Even(a) => format!("{} % 2 == 0", x(a)),
        Cond::Gt(a, k) => format!("{} > {k}", x(a)),
    }
}

fn block(out: &mut String, k: usize, body: &[St], d: usize) {
    for s in body {
        stmt(out, k, s, d);
    }
}

fn stmt(out: &mut String, k: usize, s: &St, d: usize) {
    let pad = "    ".repeat(d);
    let or = |o: &Option<i64>| o.map(|v| format!(" ?? {v}")).unwrap_or_default();
    match s {
        St::Bump(a) => {
            let _ = writeln!(out, "{pad}n = (n + {}) % {M}", x(a));
        }
        St::Print(id) => {
            let _ = writeln!(out, "{pad}print(\"m{k} p{id} {{n}}\")");
        }
        St::CallDep {
            id,
            dep,
            f,
            arg,
            or: o,
        } => {
            let _ = writeln!(out, "{pad}let r{id} = a{dep}.f{f}({}){}", x(arg), or(o));
            let _ = writeln!(out, "{pad}n = (n + r{id}) % {M}");
        }
        St::CallOwn { id, f, arg, or: o } => {
            let _ = writeln!(out, "{pad}let r{id} = f{f}({}){}", x(arg), or(o));
            let _ = writeln!(out, "{pad}n = (n + r{id}) % {M}");
        }
        St::If(c, a, b) => {
            let _ = writeln!(out, "{pad}if {} {{", cond(c));
            block(out, k, a, d + 1);
            if !b.is_empty() {
                let _ = writeln!(out, "{pad}}} else {{");
                block(out, k, b, d + 1);
            }
            let _ = writeln!(out, "{pad}}}");
        }
        St::Fail(c) => {
            let _ = writeln!(out, "{pad}if {} {{\n{pad}    fail .no\n{pad}}}", cond(c));
        }
        St::Emit(a) => {
            let _ = writeln!(out, "{pad}emit ev{k}(p: {})", x(a));
        }
        St::Quiet(a) => {
            let _ = writeln!(out, "{pad}emit quiet{k}(p: {})", x(a));
        }
        St::IfMod(j, body) => {
            let _ = writeln!(out, "{pad}if mod m{j} {{");
            block(out, k, body, d + 1);
            let _ = writeln!(out, "{pad}}}");
        }
        St::Pokes { id, arg } => {
            let _ = writeln!(out, "{pad}for t in world.all(Tr) {{");
            let _ = writeln!(out, "{pad}    let r{id} = t.poke({})", x(arg));
            let _ = writeln!(out, "{pad}    n = (n + r{id}) % {M}");
            let _ = writeln!(out, "{pad}}}");
        }
    }
}

impl Program {
    /// The entry the plan calls last: the last mod's `report`, which gives its `n`.
    pub fn report(&self) -> String {
        report(self.mods.len() - 1)
    }

    /// The program in the toy's format of several mods, its plan's line first.
    pub fn source(&self) -> String {
        let mut out = format!("// run: ticks {}, call {}\n", self.ticks, self.report());
        for (k, m) in self.mods.iter().enumerate() {
            let mut head = format!("// mod m{k}");
            if !m.deps.is_empty() {
                let uses: Vec<String> = m
                    .deps
                    .iter()
                    .map(|(d, o)| format!("m{d}{}", if *o { "?" } else { "" }))
                    .collect();
                head += &format!(" uses {}", uses.join(", "));
            }
            if m.unloaded {
                head += " unloaded";
            }
            let _ = writeln!(out, "{head}");
            if m.fns.iter().any(|f| f.fails) {
                let _ = writeln!(out, "pub enum Short{k} {{ no }}\n");
            }
            if k == 0 {
                let _ = writeln!(
                    out,
                    "pub trait Tr {{\n    fn poke(p: int) -> int acts\n}}\n"
                );
            }
            let offers = if m.poke.is_some() { ": Tr" } else { "" };
            let _ = writeln!(out, "pub actor A{k}{offers} {{");
            for d in m.required() {
                let _ = writeln!(out, "    needs a{d}: A{d}");
            }
            let _ = writeln!(out, "    pub var n = {}", m.init);
            if m.event {
                let _ = writeln!(out, "    pub event ev{k}(p: int)");
            }
            let _ = writeln!(out, "    event quiet{k}(p: int)");
            for (i, f) in m.fns.iter().enumerate() {
                let fails = if f.fails {
                    format!(" fails Short{k}")
                } else {
                    String::new()
                };
                let _ = writeln!(out, "\n    pub fn f{i}(p: int) -> int{fails} {{");
                block(&mut out, k, &f.body, 2);
                let _ = writeln!(out, "        return {}\n    }}", x(&f.ret));
            }
            if let Some((body, ret)) = &m.poke {
                let _ = writeln!(out, "\n    fn poke(p: int) -> int acts {{");
                block(&mut out, k, body, 2);
                let _ = writeln!(out, "        return {}\n    }}", x(ret));
            }
            let handler = |out: &mut String, head: &str, body: &[St]| {
                let _ = writeln!(out, "\n    {head} {{");
                block(out, k, body, 2);
                let _ = writeln!(out, "    }}");
            };
            handler(&mut out, "on start", &m.start);
            if let Some(t) = &m.tick {
                handler(&mut out, "on tick", t);
            }
            if let Some(h) = &m.own_hear {
                handler(&mut out, &format!("on ev{k}(p: int)"), h);
            }
            for (j, h) in &m.hears {
                handler(&mut out, &format!("on a{j}.ev{j}(p: int)"), h);
            }
            let _ = writeln!(out, "\n    fn report() -> int => n");
            let _ = writeln!(out, "}}");
        }
        out
    }
}

// ---- generating -------------------------------------------------------------------

/// What a body may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    /// `f<i>`: called by dependents, so no `world.all`.
    Fn { index: usize, fails: bool },
    /// `poke`: called through the trait from any mod's handler, so it calls no one.
    Poke,
    /// `on start`, `on tick`: runs of their own; they may raise.
    Top,
    /// A handler of an event: it raises nothing, nor calls what may.
    Hear,
    /// A handler of the actor's own event, as [`Body::Hear`]; it also asks no
    /// `world.all(Tr)`. The event may be raised by a function another mod called, and
    /// then its handlers run at the end of that call, inside the caller's run: a poke
    /// of the caller would call back into a mod whose run is in progress, a trap.
    OwnHear,
    /// Inside `if mod`: the mod's own state only.
    IfMod,
}

struct Gen<'r> {
    rng: &'r mut Rng,
    /// The mod being written, and the mods before it.
    k: usize,
    mods: Vec<Mod>,
    next: usize,
    /// The lets in scope.
    lets: Vec<Vec<usize>>,
    /// Whether the body being written has a parameter.
    param: bool,
}

impl Gen<'_> {
    fn me(&self) -> &Mod {
        &self.mods[self.k]
    }

    fn fresh(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    fn x(&mut self, depth: u32, body: Body) -> X {
        let lets: Vec<usize> = self.lets.iter().flatten().copied().collect();
        let deps: Vec<usize> = self.me().required().collect();
        let leaf = |g: &mut Gen<'_>| match g.rng.below(11) {
            0..=2 => X::Lit(g.rng.range(0, 40)),
            3 | 4 if g.param => X::Param,
            5 | 6 if !lets.is_empty() => X::Let(*g.rng.pick(&lets)),
            7 | 8 if !deps.is_empty() && body != Body::Poke => X::DepN(*g.rng.pick(&deps)),
            _ => X::N,
        };
        match self.rng.below(if depth == 0 { 1 } else { 4 }) {
            1 => X::Add(
                Box::new(self.x(depth - 1, body)),
                Box::new(self.x(depth - 1, body)),
            ),
            2 => X::Mod7(Box::new(self.x(depth - 1, body))),
            _ => leaf(self),
        }
    }

    fn cond(&mut self, body: Body) -> Cond {
        let a = self.x(1, body);
        if self.rng.chance(1, 2) {
            Cond::Even(a)
        } else {
            Cond::Gt(a, self.rng.range(0, 30))
        }
    }

    /// Whether mod `m`'s function `f` may raise an event, itself or through what it
    /// calls.
    fn may_raise(&self, m: usize, f: usize) -> bool {
        fn walk(g: &Gen<'_>, m: usize, body: &[St]) -> bool {
            body.iter().any(|s| match s {
                St::Emit(_) => true,
                St::CallDep { dep, f, .. } => g.may_raise(*dep, *f),
                St::CallOwn { f, .. } => g.may_raise(m, *f),
                St::If(_, a, b) => walk(g, m, a) || walk(g, m, b),
                St::IfMod(_, b) => walk(g, m, b),
                _ => false,
            })
        }
        walk(self, m, &self.mods[m].fns[f].body)
    }

    /// A call this body may make: into a required dependency, or one of the mod's
    /// own functions written before it.
    fn call(&mut self, body: Body) -> Option<St> {
        let me = self.k;
        let mut targets: Vec<(Option<usize>, usize)> = Vec::new();
        for d in self.me().required() {
            for f in 0..self.mods[d].fns.len() {
                targets.push((Some(d), f));
            }
        }
        let own = match body {
            Body::Fn { index, .. } => index,
            _ => self.me().fns.len(),
        };
        for f in 0..own {
            targets.push((None, f));
        }
        if matches!(body, Body::Hear | Body::OwnHear) {
            targets.retain(|(d, f)| !self.may_raise(d.unwrap_or(me), *f));
        }
        if targets.is_empty() {
            return None;
        }
        let (dep, f) = *self.rng.pick(&targets);
        let arg = self.x(1, body);
        let fails = self.mods[dep.unwrap_or(me)].fns[f].fails;
        let or = fails.then(|| self.rng.range(0, 50));
        let id = self.fresh();
        self.lets.last_mut().expect("a scope").push(id);
        Some(match dep {
            Some(dep) => St::CallDep {
                id,
                dep,
                f,
                arg,
                or,
            },
            None => St::CallOwn { id, f, arg, or },
        })
    }

    fn stmt(&mut self, body: Body, depth: u32) -> Option<St> {
        let fails = matches!(body, Body::Fn { fails: true, .. });
        Some(match self.rng.below(16) {
            0..=1 => St::Bump(self.x(2, body)),
            2..=4 => St::Print(self.fresh()),
            5..=8 if !matches!(body, Body::Poke | Body::IfMod) => self.call(body)?,
            9 if depth > 0 => {
                let c = self.cond(body);
                let n = 1 + self.rng.below(3);
                let a = self.block(body, depth - 1, n);
                let b = if self.rng.chance(1, 2) {
                    let n = self.rng.below(3);
                    self.block(body, depth - 1, n)
                } else {
                    Vec::new()
                };
                St::If(c, a, b)
            }
            10 | 15 if fails => St::Fail(self.cond(body)),
            11 | 14 if matches!(body, Body::Fn { .. } | Body::Top) => {
                if self.me().event && self.rng.chance(2, 3) {
                    St::Emit(self.x(1, body))
                } else {
                    St::Quiet(self.x(1, body))
                }
            }
            12 if !matches!(body, Body::Poke | Body::IfMod) => {
                let opt: Vec<usize> = self.me().optional().collect();
                if opt.is_empty() {
                    return None;
                }
                let j = *self.rng.pick(&opt);
                let n = 1 + self.rng.below(3);
                let inner = self.block(Body::IfMod, 0, n);
                St::IfMod(j, inner)
            }
            13 if matches!(body, Body::Top | Body::Hear) && self.names_trait() => {
                let arg = self.x(1, body);
                St::Pokes {
                    id: self.fresh(),
                    arg,
                }
            }
            _ => St::Bump(self.x(1, body)),
        })
    }

    /// Whether the mod can name `m0`'s trait.
    fn names_trait(&self) -> bool {
        self.k == 0 || self.me().deps.get(&0) == Some(&false)
    }

    fn block(&mut self, body: Body, depth: u32, n: u64) -> Vec<St> {
        self.lets.push(Vec::new());
        let out = (0..n).filter_map(|_| self.stmt(body, depth)).collect();
        self.lets.pop();
        out
    }

    /// A body with a parameter or not, its statements, and (for a function) what it
    /// returns.
    fn body(&mut self, body: Body, param: bool, n: u64) -> (Vec<St>, X) {
        self.param = param;
        self.lets = vec![Vec::new()];
        let stmts = (0..n).filter_map(|_| self.stmt(body, 2)).collect();
        let ret = self.x(2, body);
        (stmts, ret)
    }
}

/// A program of two to four mods.
pub fn program(rng: &mut Rng) -> Program {
    let count = 2 + rng.below(3) as usize;
    let mut mods: Vec<Mod> = Vec::new();
    for k in 0..count {
        let mut deps = BTreeMap::new();
        for j in 0..k {
            if rng.chance(2, 3) {
                deps.insert(j, rng.chance(1, 4));
            }
        }
        // The last mod reports, so it uses at least the one before it.
        if k == count - 1 && deps.is_empty() {
            deps.insert(k - 1, false);
        }
        mods.push(Mod {
            deps,
            unloaded: false,
            init: rng.range(0, 30),
            event: rng.chance(1, 2),
            poke: None,
            fns: Vec::new(),
            start: Vec::new(),
            tick: None,
            own_hear: None,
            hears: Vec::new(),
        });
    }
    // A mod only its dependents' optional uses name may be left unloaded.
    for k in 0..count - 1 {
        let only_optional = (k + 1..count).all(|d| mods[d].deps.get(&k) != Some(&false));
        if only_optional && rng.chance(1, 2) {
            mods[k].unloaded = true;
        }
    }
    let ticks = rng.below(3) as u32;
    let mut g = Gen {
        rng,
        k: 0,
        mods,
        next: 0,
        lets: Vec::new(),
        param: false,
    };
    for k in 0..count {
        g.k = k;
        let nf = g.rng.below(4) as usize;
        for index in 0..nf {
            let fails = g.rng.chance(1, 2);
            let n = 1 + g.rng.below(4);
            let (body, ret) = g.body(Body::Fn { index, fails }, true, n);
            g.mods[k].fns.push(Fun { fails, body, ret });
        }
        if g.names_trait() && g.rng.chance(1, 2) {
            let n = g.rng.below(3);
            let poke = g.body(Body::Poke, true, n);
            g.mods[k].poke = Some(poke);
        }
        let n = 2 + g.rng.below(6);
        g.mods[k].start = g.body(Body::Top, false, n).0;
        if g.rng.chance(1, 2) {
            let n = 1 + g.rng.below(3);
            g.mods[k].tick = Some(g.body(Body::Top, false, n).0);
        }
        if g.mods[k].event && g.rng.chance(1, 2) {
            let n = 1 + g.rng.below(3);
            g.mods[k].own_hear = Some(g.body(Body::OwnHear, true, n).0);
        }
        let required: Vec<usize> = g.mods[k].required().collect();
        for j in required {
            if g.mods[j].event && g.rng.chance(2, 3) {
                let n = 1 + g.rng.below(3);
                let h = g.body(Body::Hear, true, n).0;
                g.mods[k].hears.push((j, h));
            }
        }
    }
    Program {
        mods: g.mods,
        ticks,
    }
}

// ---- shrinking --------------------------------------------------------------------

/// Each statement list `body` becomes with one statement dropped, at any depth.
pub fn drops(body: &[St]) -> Vec<Vec<St>> {
    let mut out = Vec::new();
    for i in 0..body.len() {
        let mut b = body.to_vec();
        b.remove(i);
        out.push(b);
        let with = |s: St| {
            let mut b = body.to_vec();
            b[i] = s;
            b
        };
        match &body[i] {
            St::If(c, a, e) => {
                out.extend(
                    drops(a)
                        .into_iter()
                        .map(|a2| with(St::If(c.clone(), a2, e.clone()))),
                );
                out.extend(
                    drops(e)
                        .into_iter()
                        .map(|e2| with(St::If(c.clone(), a.clone(), e2))),
                );
            }
            St::IfMod(j, a) => out.extend(drops(a).into_iter().map(|a2| with(St::IfMod(*j, a2)))),
            _ => {}
        }
    }
    out
}

impl Mod {
    /// Every statement list of the mod.
    fn bodies_mut(&mut self) -> Vec<&mut Vec<St>> {
        let mut out: Vec<&mut Vec<St>> = self.fns.iter_mut().map(|f| &mut f.body).collect();
        out.extend(self.poke.iter_mut().map(|(b, _)| b));
        out.push(&mut self.start);
        out.extend(self.tick.iter_mut());
        out.extend(self.own_hear.iter_mut());
        out.extend(self.hears.iter_mut().map(|(_, b)| b));
        out
    }
}

impl Program {
    /// The program with one statement dropped, every way, or its ticks cut: what a
    /// failure is shrunk through.
    pub fn smaller(&self) -> Vec<Program> {
        let mut out = Vec::new();
        if self.ticks > 0 {
            out.push(Program {
                ticks: self.ticks - 1,
                ..self.clone()
            });
        }
        for k in 0..self.mods.len() {
            let count = self.mods[k].clone().bodies_mut().len();
            for b in 0..count {
                let body = self.mods[k].clone().bodies_mut()[b].clone();
                for cand in drops(&body) {
                    let mut p = self.clone();
                    *p.mods[k].bodies_mut()[b] = cand;
                    out.push(p);
                }
            }
        }
        out
    }
}
