//! Programs on the net host's many nodes, and its three runners
//! ([`patina_net::run`]).
//!
//! [`program`] writes one mod of one to three parts (`P0`, `P1`, …) and two to four
//! nodes, each carrying one or two of the parts. Each part keeps a number `n` (always
//! `% 997`), offers functions that may fail (`pub fn f<i>(p: int) -> int [fails
//! Short]`) and a function that waits (`pub fn slow`), and raises an event `ev` from
//! its `on beat`. Its handlers call other nodes' parts (found with `world.all`, by
//! place), and start calls of their own (`w<i>`) that wait a while, then call another
//! node's `slow` or wait for another node's `ev`. A function of part `k` calls only the
//! parts after `k`, so no chain of calls returns to its part; one may still come back
//! to a node whose run is in progress, which the net host refuses (the run faults),
//! the same on every runner. The plan beats the clock a few times and may reload the
//! mod between beats.
//!
//! [`transcripts`] runs a program on the interpreter, wasmi and wasmtime, as the net
//! conformance does, and requires one transcript.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use patina_link::generic::GenericLinked;
use patina_net::run::{self, Plan, Schedule, build, interp, wasm};

use crate::net_component::ComponentTier;
use crate::rng::Rng;

/// A number: a literal, the function's parameter, the part's `n`, or the beat.
#[derive(Clone, Debug)]
pub enum X {
    Lit(i64),
    Param,
    N,
    Now,
}

/// A statement.
#[derive(Clone, Debug)]
pub enum St {
    /// `n = (n + x) % 997`.
    Bump(X),
    /// A line logged with `n`.
    Log,
    /// Function `f` of part `kind`, on the node at place `at` of `world.all`, called
    /// with `arg`; its answer added to `n`.
    Call {
        kind: usize,
        at: usize,
        f: usize,
        arg: X,
    },
    /// The statements, when `x` is even.
    If(X, Vec<St>),
    /// `fail .short` when `n % 3` is the number (only in a function that fails).
    Fail(i64),
    /// `emit ev(v: x)` (only in `on beat`).
    Emit(X),
    /// `start w<i>(x)` (only in a handler).
    Start(usize, X),
}

/// `pub fn f<i>(p: int) -> int`, failing or not.
#[derive(Clone, Debug)]
pub struct Fun {
    pub fails: bool,
    pub body: Vec<St>,
    pub ret: X,
}

/// What a started call waits for once its own wait is over.
#[derive(Clone, Debug)]
pub enum Then {
    /// Part `kind`'s `slow`, on the node at place `at`.
    Slow(usize, usize),
    /// Part `kind`'s `ev`, raised on the node at place `at`.
    Event(usize, usize),
    /// Nothing more.
    Done,
}

/// `fn w<i>(p: int)`: a wait of `tenths` tenths of a second, statements, then `then`.
#[derive(Clone, Debug)]
pub struct Waiter {
    pub tenths: u32,
    pub body: Vec<St>,
    pub then: Then,
}

/// A part.
#[derive(Clone, Debug)]
pub struct Part {
    pub fns: Vec<Fun>,
    /// How long `slow` waits, in tenths of a second.
    pub slow: u32,
    pub waiters: Vec<Waiter>,
    pub start: Vec<St>,
    pub beat: Option<Vec<St>>,
}

/// A program: its parts, the parts each node carries, and the plan's clock.
#[derive(Clone, Debug)]
pub struct Program {
    pub parts: Vec<Part>,
    pub nodes: Vec<Vec<usize>>,
    pub beats: u32,
    pub reload: Option<u32>,
}

// ---- writing ----------------------------------------------------------------------

fn x(e: &X) -> String {
    match e {
        X::Lit(v) => v.to_string(),
        X::Param => "p".into(),
        X::N => "n".into(),
        X::Now => "clock.now()".into(),
    }
}

/// The writer's state: the part being written, the program, and a counter that names
/// each statement's locals apart.
struct W<'p> {
    p: &'p Program,
    k: usize,
    id: usize,
    out: String,
}

impl W<'_> {
    fn line(&mut self, d: usize, text: &str) {
        for l in text.lines() {
            let _ = writeln!(self.out, "{}{l}", "    ".repeat(d));
        }
    }

    fn body(&mut self, sts: &[St], d: usize) {
        for s in sts {
            self.id += 1;
            let (i, k) = (self.id, self.k);
            match s {
                St::Bump(e) => self.line(d, &format!("n = (n + {}) % 997", x(e))),
                St::Log => self.line(d, &format!("log.line(\"p{k} {i}: {{n}}\")")),
                St::Call { kind, at, f, arg } => {
                    let or = if self.p.parts[*kind].fns[*f].fails {
                        " ?? -1"
                    } else {
                        ""
                    };
                    self.line(
                        d,
                        &format!(
                            "let all{i} = world.all(P{kind})\nif let b{i}: Node with P{kind} = all{i}[{at}] {{\n    let r{i} = b{i}.P{kind}.f{f}({}){or}\n    n = (n + r{i}) % 997\n    log.line(\"p{k} {i} got {{r{i}}}\")\n}}",
                            x(arg)
                        ),
                    );
                }
                St::If(e, inner) => {
                    self.line(d, &format!("if {} % 2 == 0 {{", x(e)));
                    self.body(inner, d + 1);
                    self.line(d, "}");
                }
                St::Fail(r) => self.line(d, &format!("if n % 3 == {r} {{\n    fail .short\n}}")),
                St::Emit(e) => self.line(d, &format!("emit ev(v: {})", x(e))),
                St::Start(w, e) => self.line(d, &format!("start w{w}({})", x(e))),
            }
        }
    }

    fn part(&mut self, part: &Part) {
        let k = self.k;
        self.line(0, &format!("part P{k} {{"));
        self.line(1, &format!("var n = {k}\nevent ev(v: int)"));
        for (i, f) in part.fns.iter().enumerate() {
            let fails = if f.fails { " fails Short" } else { "" };
            self.line(1, &format!("\npub fn f{i}(p: int) -> int{fails} {{"));
            self.body(&f.body, 2);
            self.line(2, &format!("return ({}) % 997", x(&f.ret)));
            self.line(1, "}");
        }
        self.line(
            1,
            &format!(
                "\npub fn slow(p: int) -> int {{\n    wait 0.{}s\n    n = (n + p) % 997\n    log.line(\"p{k} slow {{p}} at {{clock.now()}}\")\n    return n\n}}",
                part.slow
            ),
        );
        for (i, w) in part.waiters.iter().enumerate() {
            self.line(
                1,
                &format!("\nfn w{i}(p: int) {{\n    wait 0.{}s", w.tenths),
            );
            self.body(&w.body, 2);
            self.id += 1;
            let j = self.id;
            let (kind, at, call) = match w.then {
                Then::Slow(kind, at) => (kind, at, format!("b{j}.P{kind}.slow(p)")),
                Then::Event(kind, at) => (kind, at, format!("wait b{j}.P{kind}.ev ?? -1")),
                Then::Done => {
                    self.line(1, "}");
                    continue;
                }
            };
            self.line(
                2,
                &format!(
                    "let all{j} = world.all(P{kind})\nif let b{j}: Node with P{kind} = all{j}[{at}] {{\n    let r{j} = {call}\n    n = (n + r{j}) % 997\n    log.line(\"p{k} w{i} got {{r{j}}} at {{clock.now()}}\")\n}}"
                ),
            );
            self.line(1, "}");
        }
        self.line(1, "\non start {");
        self.body(&part.start, 2);
        self.line(1, "}");
        if let Some(b) = &part.beat {
            self.line(1, "\non beat {");
            self.body(b, 2);
            self.line(1, "}");
        }
        self.line(1, "\nfn report() -> int => n");
        self.line(0, "}\n");
    }
}

impl Program {
    /// The plan's `// run:` line.
    pub fn plan(&self) -> String {
        let mut words: Vec<String> = (self.nodes.iter().enumerate())
            .map(|(h, parts)| {
                let names: Vec<String> = parts.iter().map(|k| format!("P{k}")).collect();
                format!("node {} {}", h + 1, names.join(" "))
            })
            .collect();
        words.push(format!("beats {}", self.beats));
        if let Some(r) = self.reload {
            words.push(format!("reload {r}"));
        }
        words.push(format!("call 1 P{}.report", self.nodes[0][0]));
        format!("// run: {}", words.join(", "))
    }

    /// The program's script.
    pub fn source(&self) -> String {
        let mut w = W {
            p: self,
            k: 0,
            id: 0,
            out: format!("{}\npub enum Short {{ short }}\n\n", self.plan()),
        };
        for (k, part) in self.parts.iter().enumerate() {
            w.k = k;
            w.part(part);
        }
        w.out
    }
}

// ---- generating -------------------------------------------------------------------

/// What a body may do: where it is, and which parts it may call.
#[derive(Clone, Copy)]
struct Room<'a> {
    fns: &'a [Vec<bool>],
    /// The first part it may call (a function calls only the parts after its own).
    calls_from: usize,
    fails: bool,
    beat: bool,
    waiters: usize,
    nodes: usize,
}

fn num(r: &mut Rng, param: bool) -> X {
    match r.below(if param { 5 } else { 4 }) {
        0 | 1 => X::Lit(r.range(0, 9)),
        2 => X::N,
        3 => X::Now,
        _ => X::Param,
    }
}

fn st(r: &mut Rng, room: Room, param: bool, depth: u32) -> St {
    loop {
        match r.below(12) {
            0 | 1 => return St::Bump(num(r, param)),
            2 | 3 => return St::Log,
            4..=6 => {
                let kinds: Vec<usize> = (room.calls_from..room.fns.len())
                    .filter(|k| !room.fns[*k].is_empty())
                    .collect();
                if kinds.is_empty() {
                    continue;
                }
                let kind = *r.pick(&kinds);
                return St::Call {
                    kind,
                    at: r.index(room.nodes),
                    f: r.index(room.fns[kind].len()),
                    arg: num(r, param),
                };
            }
            7 if depth < 2 => {
                let n = 1 + r.below(3);
                let inner = (0..n).map(|_| st(r, room, param, depth + 1)).collect();
                return St::If(num(r, param), inner);
            }
            8 if room.fails => return St::Fail(r.range(0, 2)),
            9 | 10 if room.beat => return St::Emit(num(r, param)),
            11 if room.waiters > 0 => return St::Start(r.index(room.waiters), num(r, param)),
            _ => {}
        }
    }
}

fn body(r: &mut Rng, room: Room, param: bool, n: u64) -> Vec<St> {
    (0..n).map(|_| st(r, room, param, 0)).collect()
}

/// A program of one to three parts on two to four nodes.
pub fn program(r: &mut Rng) -> Program {
    let count = 1 + r.index(3);
    let nodes: Vec<Vec<usize>> = (0..2 + r.index(3))
        .map(|_| {
            let a = r.index(count);
            let b = r.index(count);
            if a == b { vec![a] } else { vec![a, b] }
        })
        .collect();
    // Which parts' functions fail: known before any body is written, as calls need it.
    let fns: Vec<Vec<bool>> = (0..count)
        .map(|_| (0..r.below(3)).map(|_| r.chance(1, 2)).collect())
        .collect();
    let places = nodes.len() + 1;
    let room = |k: usize| Room {
        fns: &fns,
        calls_from: k + 1,
        fails: false,
        beat: false,
        waiters: 0,
        nodes: places,
    };
    let mut parts = Vec::new();
    for (k, kinds) in fns.iter().enumerate() {
        let funs = (kinds.iter())
            .map(|&fails| {
                let n = 1 + r.below(4);
                Fun {
                    fails,
                    body: body(r, Room { fails, ..room(k) }, true, n),
                    ret: num(r, true),
                }
            })
            .collect();
        let waiters: Vec<Waiter> = (0..r.below(3))
            .map(|_| {
                let n = r.below(3);
                let then = match r.below(3) {
                    0 => Then::Slow(r.index(count), r.index(places)),
                    1 => Then::Event(r.index(count), r.index(places)),
                    _ => Then::Done,
                };
                Waiter {
                    tenths: 1 + r.below(9) as u32,
                    body: body(
                        r,
                        Room {
                            calls_from: 0,
                            ..room(k)
                        },
                        true,
                        n,
                    ),
                    then,
                }
            })
            .collect();
        let handler = Room {
            calls_from: 0,
            waiters: waiters.len(),
            ..room(k)
        };
        let n = 2 + r.below(5);
        let start = body(r, handler, false, n);
        let beat = r.chance(2, 3).then(|| {
            let n = 1 + r.below(3);
            body(
                r,
                Room {
                    beat: true,
                    ..handler
                },
                false,
                n,
            )
        });
        parts.push(Part {
            fns: funs,
            slow: 1 + r.below(9) as u32,
            waiters,
            start,
            beat,
        });
    }
    let beats = r.below(8) as u32;
    Program {
        parts,
        nodes,
        beats,
        reload: (beats > 0 && r.chance(1, 2)).then(|| r.below(u64::from(beats)) as u32),
    }
}

// ---- shrinking --------------------------------------------------------------------

impl Program {
    /// Every body, as a path: part, then which (0 start, 1 beat, 2+ functions, then
    /// waiters).
    fn bodies(&self) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        for (k, p) in self.parts.iter().enumerate() {
            out.push((k, 0, p.start.len()));
            out.push((k, 1, p.beat.as_ref().map_or(0, Vec::len)));
            for (i, f) in p.fns.iter().enumerate() {
                out.push((k, 2 + i, f.body.len()));
            }
            for (i, w) in p.waiters.iter().enumerate() {
                out.push((k, 2 + p.fns.len() + i, w.body.len()));
            }
        }
        out
    }

    fn body_mut(&mut self, k: usize, b: usize) -> &mut Vec<St> {
        let p = &mut self.parts[k];
        match b {
            0 => &mut p.start,
            1 => p.beat.as_mut().expect("a beat"),
            b if b - 2 < p.fns.len() => &mut p.fns[b - 2].body,
            b => &mut p.waiters[b - 2 - p.fns.len()].body,
        }
    }

    /// The program with a beat, the reload, a node or a statement fewer, every way.
    pub fn smaller(&self) -> Vec<Program> {
        let mut out = Vec::new();
        if self.beats > 0 {
            let mut p = self.clone();
            p.beats -= 1;
            p.reload = p.reload.filter(|r| *r < p.beats);
            out.push(p);
        }
        if self.reload.is_some() {
            out.push(Program {
                reload: None,
                ..self.clone()
            });
        }
        if self.nodes.len() > 1 {
            let mut p = self.clone();
            p.nodes.pop();
            out.push(p);
        }
        for (k, b, len) in self.bodies() {
            for i in 0..len {
                let mut p = self.clone();
                p.body_mut(k, b).remove(i);
                out.push(p);
            }
        }
        out
    }
}

// ---- running ----------------------------------------------------------------------

/// The script `src` on the net host's three runners: their one transcript, or how
/// they differ. A script that doesn't build fails with `build:`, one the runners
/// can't run with `broken:`, and runners that disagree with `runners:`.
pub fn transcripts(src: &str) -> Result<String, String> {
    let render = |t: &str, d: &[patina_sema::Diagnostic]| crate::toy::render(t, d);
    let plan = Plan::of_script(src).map_err(|e| format!("broken: {e}"))?;
    let built = build::build(src, &render).map_err(|e| format!("build: {e}"))?;
    let broken = |e: String| format!("broken: {e}");
    let schedule = Schedule::of(&built.units).map_err(broken)?;
    let nodes = plan.carried(&built.units).map_err(broken)?;
    let code = interp::compile(&built.analysis).map_err(broken)?;
    let mut tier = interp::NetInterp::new(&code, &nodes).map_err(broken)?;
    let one = (run::drive(&mut tier, &schedule, &plan, &built.units).map_err(broken)?).render();
    let table = GenericLinked::of(&built.linked)
        .ok_or("broken: the build is no generic link")?
        .calls
        .clone();
    if code.table != table {
        return Err("runners: the interpreter's call table is not the build's".into());
    }
    let named: Vec<(u64, BTreeSet<String>)> = (plan.nodes.iter())
        .map(|(h, us)| (*h, us.iter().cloned().collect()))
        .collect();
    let mut tier = wasm::NetWasm::new(
        &built.linked.core,
        build::MOD_ID,
        table.clone(),
        named.clone(),
    )
    .map_err(broken)?;
    let two = (run::drive(&mut tier, &schedule, &plan, &built.units).map_err(broken)?).render();
    let mut tier =
        ComponentTier::new(&built.linked.component, build::MOD_ID, table, named).map_err(broken)?;
    let three = (run::drive(&mut tier, &schedule, &plan, &built.units).map_err(broken)?).render();
    if one != two || one != three {
        return Err(format!(
            "runners: they disagree\n--- interpreter\n{one}--- wasmi\n{two}--- wasmtime\n{three}"
        ));
    }
    Ok(one)
}
