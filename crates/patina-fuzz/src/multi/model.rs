//! The model: a program of several mods run in Rust, as the language and the toy say.
//!
//! - **A run** is a body the runner starts (`on start`, `on tick`, the plan's call), a
//!   call into another mod (its `serve`), or a handler hearing another mod's event.
//!   Each has a queue of what its mod raised. When its body is done, each raised
//!   record is heard by the mod's own handler, then told to the host; a call's run
//!   does so before it answers.
//! - **What the host was told** waits until the outermost run ends, then goes, in the
//!   order told, to every other loaded mod that hears it, in the order the mods were
//!   loaded, each hearing a run of its own.
//! - **A call that can fail** is a transaction: when it fails, every mod's `n` is put
//!   back as it was before it, what it told the host is dropped, and, for a call of
//!   the mod's own, what it raised in the caller's queue too. Lines printed stay.
//! - `world.all(Tr)` finds the loaded mods' offers in load order; the caller's own
//!   unit is called inside its run, another mod's through a call.

use std::collections::BTreeMap;

use super::{Cond, M, Program, St, X};

/// A `fail` on its way to the call that handles it.
struct Failed;

type R<T> = Result<T, Failed>;

/// The model's state.
struct Model<'p> {
    p: &'p Program,
    n: Vec<i64>,
    lines: Vec<String>,
    /// What runs told the host, by the mod that raised it, until the outermost run
    /// ends.
    told: Vec<(usize, i64)>,
}

/// One run: its mod, its parameter, its lets, and what it raised.
struct Run {
    k: usize,
    param: i64,
    lets: BTreeMap<usize, i64>,
    queue: Vec<i64>,
}

impl Run {
    fn new(k: usize, param: i64) -> Run {
        Run {
            k,
            param,
            lets: BTreeMap::new(),
            queue: Vec::new(),
        }
    }
}

impl Model<'_> {
    fn loaded(&self, j: usize) -> bool {
        !self.p.mods[j].unloaded
    }

    fn x(&self, r: &Run, e: &X) -> i64 {
        match e {
            X::Lit(v) => *v,
            X::Param => r.param,
            X::N => self.n[r.k],
            X::DepN(j) => self.n[*j],
            X::Let(id) => r.lets[id],
            X::Add(a, b) => (self.x(r, a) + self.x(r, b)) % M,
            X::Mod7(a) => self.x(r, a) % 7,
        }
    }

    fn cond(&self, r: &Run, c: &Cond) -> bool {
        match c {
            Cond::Even(a) => self.x(r, a) % 2 == 0,
            Cond::Gt(a, k) => self.x(r, a) > *k,
        }
    }

    fn bump(&mut self, k: usize, by: i64) {
        self.n[k] = (self.n[k] + by) % M;
    }

    fn block(&mut self, r: &mut Run, body: &[St]) -> R<()> {
        body.iter().try_for_each(|s| self.stmt(r, s))
    }

    fn stmt(&mut self, r: &mut Run, s: &St) -> R<()> {
        let k = r.k;
        match s {
            St::Bump(a) => {
                let v = self.x(r, a);
                self.bump(k, v);
            }
            St::Print(id) => self.lines.push(format!("m{k} p{id} {}", self.n[k])),
            St::CallDep {
                id,
                dep,
                f,
                arg,
                or,
            } => {
                let a = self.x(r, arg);
                let v = self.call_dep(*dep, *f, a, *or);
                r.lets.insert(*id, v);
                self.bump(k, v);
            }
            St::CallOwn { id, f, arg, or } => {
                let a = self.x(r, arg);
                let v = self.call_own(r, *f, a, *or);
                r.lets.insert(*id, v);
                self.bump(k, v);
            }
            St::If(c, a, b) => {
                let body = if self.cond(r, c) { a } else { b };
                self.block(r, body)?;
            }
            St::Fail(c) => {
                if self.cond(r, c) {
                    return Err(Failed);
                }
            }
            St::Emit(a) => {
                let v = self.x(r, a);
                r.queue.push(v);
            }
            // Nothing hears it.
            St::Quiet(_) => {}
            St::IfMod(j, body) => {
                if self.loaded(*j) {
                    self.block(r, body)?;
                }
            }
            St::Pokes { id, arg } => {
                let p = self.p;
                for j in 0..p.mods.len() {
                    let Some((body, ret)) = &p.mods[j].poke else {
                        continue;
                    };
                    if !self.loaded(j) {
                        continue;
                    }
                    let a = self.x(r, arg);
                    let v = if j == k {
                        // The run's own unit: called inside the run.
                        let mut own = Run::new(k, a);
                        self.block(&mut own, body).ok();
                        self.x(&own, ret)
                    } else {
                        let mut call = Run::new(j, a);
                        self.block(&mut call, body).ok();
                        let v = self.x(&call, ret);
                        self.finish(call);
                        v
                    };
                    r.lets.insert(*id, v);
                    self.bump(k, v);
                }
            }
        }
        Ok(())
    }

    /// Mod `dep`'s `f<f>` called with `a`: a run of its own, inside the caller's.
    fn call_dep(&mut self, dep: usize, f: usize, a: i64, or: Option<i64>) -> i64 {
        let p = self.p;
        let fun = &p.mods[dep].fns[f];
        let (n, told) = (self.n.clone(), self.told.len());
        let mut call = Run::new(dep, a);
        match self.block(&mut call, &fun.body) {
            Ok(()) => {
                let v = self.x(&call, &fun.ret);
                self.finish(call);
                v
            }
            Err(Failed) => {
                self.n = n;
                self.told.truncate(told);
                or.expect("a call of a function that fails is handled")
            }
        }
    }

    /// The run's own `f<f>` called with `a`, inside the run.
    fn call_own(&mut self, r: &mut Run, f: usize, a: i64, or: Option<i64>) -> i64 {
        let p = self.p;
        let fun = &p.mods[r.k].fns[f];
        let (n, told, queued) = (self.n.clone(), self.told.len(), r.queue.len());
        let mut inner = Run {
            k: r.k,
            param: a,
            lets: BTreeMap::new(),
            queue: std::mem::take(&mut r.queue),
        };
        let out = self.block(&mut inner, &fun.body);
        r.queue = inner.queue;
        match out {
            Ok(()) => {
                let mut ret = Run::new(r.k, a);
                ret.lets = inner.lets;
                self.x(&ret, &fun.ret)
            }
            Err(Failed) => {
                self.n = n;
                self.told.truncate(told);
                r.queue.truncate(queued);
                or.expect("a call of a function that fails is handled")
            }
        }
    }

    /// A run's body is done: each record it raised heard by its mod's own handler,
    /// then told to the host.
    fn finish(&mut self, r: Run) {
        let (k, p) = (r.k, self.p);
        for v in r.queue {
            if let Some(h) = &p.mods[k].own_hear {
                let mut hear = Run::new(k, v);
                self.block(&mut hear, h).ok();
            }
            self.told.push((k, v));
        }
    }

    /// A run the runner starts, then what it told the host handed on.
    fn top(&mut self, k: usize, body: &[St]) {
        let mut r = Run::new(k, 0);
        self.block(&mut r, body).ok();
        self.finish(r);
        let p = self.p;
        while !self.told.is_empty() {
            let (from, v) = self.told.remove(0);
            for j in 0..p.mods.len() {
                if j == from || !self.loaded(j) {
                    continue;
                }
                for (_, h) in p.mods[j].hears.iter().filter(|(d, _)| *d == from) {
                    let mut hear = Run::new(j, v);
                    self.block(&mut hear, h).ok();
                    self.finish(hear);
                }
            }
        }
    }
}

impl Program {
    /// What the toy's runners must print for the program: the transcript its plan
    /// gives ([`patina_toy::run::Transcript::render`]), then, for each loaded mod, a
    /// line `m<k> = <n>` with what its `report` gives after the plan.
    pub fn expected(&self) -> String {
        let mut m = Model {
            p: self,
            n: self.mods.iter().map(|m| m.init).collect(),
            lines: Vec::new(),
            told: Vec::new(),
        };
        let loaded: Vec<usize> = (0..self.mods.len()).filter(|j| m.loaded(*j)).collect();
        for &k in &loaded {
            m.top(k, &self.mods[k].start);
        }
        for _ in 0..self.ticks {
            for &k in &loaded {
                if let Some(t) = &self.mods[k].tick {
                    m.top(k, t);
                }
            }
        }
        let last = self.mods.len() - 1;
        let mut out = String::new();
        for l in &m.lines {
            out += l;
            out.push('\n');
        }
        out += &format!("= {}\n", m.n[last]);
        for k in loaded {
            out += &format!("m{k} = {}\n", m.n[k]);
        }
        out
    }
}
