//! Suspended calls: what lowering needs to make a function that waits into a state
//! machine (docs/compiler-architecture.md, "`wait`: suspended functions that survive
//! a reload").
//!
//! A function that waits (or that is `start`ed) is lowered resumable: it takes a
//! `mode` after its parameters (0: a fresh call, 1: resume from the task's frames)
//! and gives a status before its results (0: it returned, 1: it paused and pushed
//! its frame, 2: it was cancelled and ran its `defer`s). Each wait, and each call of
//! a function that waits, is a **site**. Sites are numbered `1..` in source order by
//! [`analyze`]; a statement holds a contiguous range of them, which is how a resumed
//! call skips to its site: every statement runs only when the call is not resuming
//! (`rs == 0`) or its range holds the site being resumed (`rs`).
//!
//! Nothing here or in lowering is found by counting as it goes. A site is found by
//! the expression it is ([`Analysis::site_at`]), a statement's sites by the text the
//! statement covers ([`Analysis::sites_in`]), and a compiler-made value (a loop's
//! place, a `defer`'s flag, a race's due times) by the statement it belongs to
//! ([`Hidden`], [`slots`]). Lowering meets a `defer`'s body once per way out of its
//! block, and the liveness walk meets it once, where it stands: counters replayed in
//! those two orders would not agree, and once did not.
//!
//! What a frame keeps at a site is the locals **live** across it: declared before it,
//! still in scope, and read after it (or anywhere in a loop around it, which may go
//! round again). Their names and types are the site's `layout`; a site is named by
//! its source text (`wait 1s`, `Kh.count_down()`), with `#2` for a second site of the
//! same text, so an edit to other lines keeps the function's site ids and layouts
//! (decisions, M4) [decided under the owner's delegation, 2026-11-11].

use std::collections::BTreeMap;

use patina_host::{FNV_OFFSET, fnv1a};
use patina_sema::thir::{Expr, ExprKind, LocalId, Stmt, Trigger, WaitKind};
use patina_sema::{Ty, TypedBody};
use patina_syntax::TextRange;

/// A value a frame keeps that the source doesn't name: compiler-made locals. Each
/// belongs to a statement (or a `wait first`), named here by where that starts in
/// the file: two statements of one kind never start at the same place. The place is
/// only a name inside one build; a frame's layout names these values by what they
/// belong to instead ([`analyze`]), so an edit elsewhere keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Hidden {
    /// Which item of the `for` loop is next.
    ForIndex(u32),
    /// Whether the `defer` has been reached (and not yet run).
    Defer(u32),
    /// A `wait first`: the tick its time arm `a` is due.
    RaceDue(u32, u32),
    /// A `wait first` racing a call: the tick the call's wait is due (-1 for none)
    /// and whether it waits every tick.
    RaceAt(u32),
    RaceEvery(u32),
}

/// The compiler-made values every body has, waiting or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slots {
    /// Each `for` loop, by where its statement starts.
    pub fors: Vec<u32>,
    /// Each `defer`, by where its statement starts.
    pub defers: Vec<u32>,
}

/// Every `for` and `defer` of a body, wherever it stands: in a block, a `match`
/// arm, a branch of a value `if`, a `return`'s value, another `defer`.
pub fn slots(stmts: &[Stmt]) -> Slots {
    use patina_sema::thir::Node;
    let mut out = Slots::default();
    patina_sema::thir::walk(stmts, &mut |n| {
        match n {
            Node::Stmt(Stmt::For { range, .. }) => out.fors.push(range.start),
            Node::Stmt(Stmt::Defer { range, .. }) => out.defers.push(range.start),
            _ => {}
        }
        true
    });
    out
}

/// One live value of a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Live {
    Local(LocalId),
    Hidden(Hidden),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SiteInfo {
    /// Its name: the source text, made unique in the function.
    pub name: String,
    /// The engine's site number: a hash of the function and the name.
    pub id: u32,
    /// A hash of the live values' names and types.
    pub layout: u64,
    pub live: Vec<Live>,
    pub range: TextRange,
}

/// What lowering needs to know of a resumable body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Analysis {
    /// Site `k` is `sites[k - 1]`, in source order.
    pub sites: Vec<SiteInfo>,
}

impl Analysis {
    /// The number of the site the expression at `range` is.
    pub fn site_at(&self, range: TextRange) -> Option<u32> {
        self.sites
            .iter()
            .position(|s| s.range == range)
            .map(|i| i as u32 + 1)
    }

    /// The sites that stand in `range`, as numbers `a..b` (empty when it holds
    /// none): sites are numbered in source order, so they are one run.
    pub fn sites_in(&self, range: TextRange) -> (u32, u32) {
        let inside = |s: &SiteInfo| range.start <= s.range.start && s.range.start < range.end;
        match self.sites.iter().position(inside) {
            Some(first) => {
                let n = self.sites[first..].iter().take_while(|s| inside(s)).count();
                (first as u32 + 1, (first + n) as u32 + 1)
            }
            None => (0, 0),
        }
    }
}

/// The engine's number for a function: a hash of its qualified name.
pub fn function_id(qualified: &str) -> u32 {
    fnv1a(qualified.as_bytes(), FNV_OFFSET) as u32
}

/// The engine's number for a site of function `qualified`.
pub fn site_id(qualified: &str, name: &str) -> u32 {
    fnv1a(format!("{qualified}/{name}").as_bytes(), FNV_OFFSET) as u32
}

/// The start of a started function: its frame holds the arguments.
pub const START_SITE: &str = "start";

/// The layout of a function's start: its parameters' types.
pub fn start_layout(params: &[Ty]) -> u64 {
    let mut h = FNV_OFFSET;
    for t in params {
        h = fnv1a(format!("{t:?};").as_bytes(), h);
    }
    h
}

/// How many sites a list of statements holds.
pub fn count_stmts(stmts: &[Stmt]) -> u32 {
    stmts.iter().map(count_stmt).sum()
}

pub fn count_stmt(s: &Stmt) -> u32 {
    match s {
        Stmt::Let { init, .. } => count_expr(init),
        Stmt::Assign { value, .. } => count_expr(value),
        Stmt::If {
            cond,
            then,
            otherwise,
            ..
        } => count_expr(cond) + count_stmts(then) + count_stmts(otherwise),
        Stmt::Expr(e) => count_expr(e),
        Stmt::Return { value, .. } => value.as_ref().map_or(0, count_expr),
        Stmt::Emit { .. } | Stmt::Fail { .. } => 0,
        Stmt::While { cond, body, .. } => count_expr(cond) + count_stmts(body),
        Stmt::For { items, body, .. } => {
            items.iter().map(count_expr).sum::<u32>() + count_stmts(body)
        }
        Stmt::Defer { body, .. } | Stmt::Server { body, .. } => count_stmts(body),
        Stmt::IfLet {
            value,
            then,
            otherwise,
            ..
        } => count_expr(value) + count_stmts(then) + count_stmts(otherwise),
    }
}

pub fn count_expr(e: &Expr) -> u32 {
    match &e.kind {
        ExprKind::Wait(w) => {
            1 + match &w.kind {
                WaitKind::First(arms) => arms
                    .iter()
                    .map(|a| count_stmts(&a.stmts) + a.value.as_ref().map_or(0, count_expr))
                    .sum(),
                _ => 0,
            }
        }
        ExprKind::Call { waits, args, .. } => {
            u32::from(waits.is_some()) + args.iter().map(count_expr).sum::<u32>()
        }
        ExprKind::Match { scrutinee, arms } => {
            count_expr(scrutinee)
                + arms
                    .iter()
                    .map(|a| count_stmts(&a.stmts) + a.value.as_ref().map_or(0, count_expr))
                    .sum::<u32>()
        }
        ExprKind::If {
            cond,
            then,
            then_value,
            otherwise,
            else_value,
        } => {
            count_expr(cond)
                + count_stmts(then)
                + count_expr(then_value)
                + count_stmts(otherwise)
                + count_expr(else_value)
        }
        _ => 0,
    }
}

/// Where a wait may stand: at the top of a statement (`wait 1s`, `count_down()`,
/// `let x = wait first {…}`), or in a block. The first place one stands that it
/// may not, for the checker's error.
pub fn misplaced_site(stmts: &[Stmt]) -> Option<TextRange> {
    fn inner(e: &Expr) -> Option<TextRange> {
        // `e` is not at a statement's top: no site may be in it, except in blocks.
        match &e.kind {
            ExprKind::Wait(_) => Some(e.range),
            ExprKind::Call { waits: Some(_), .. } => Some(e.range),
            _ => sub(e),
        }
    }
    fn sub(e: &Expr) -> Option<TextRange> {
        let mut found = None;
        each_child(e, &mut |c| {
            if found.is_none() {
                found = inner(c);
            }
        });
        if found.is_some() {
            return found;
        }
        match &e.kind {
            ExprKind::Match { arms, .. } => arms
                .iter()
                .find_map(|a| misplaced_site(&a.stmts).or_else(|| a.value.as_ref().and_then(top))),
            ExprKind::Wait(w) => match &w.kind {
                WaitKind::First(arms) => arms.iter().find_map(|a| {
                    misplaced_site(&a.stmts).or_else(|| a.value.as_ref().and_then(top))
                }),
                _ => None,
            },
            ExprKind::If {
                then, otherwise, ..
            } => {
                // A value `if` holds no waits in this compiler.
                let n = count_stmts(then) + count_stmts(otherwise);
                (n > 0).then_some(e.range)
            }
            _ => None,
        }
    }
    fn top(e: &Expr) -> Option<TextRange> {
        match &e.kind {
            ExprKind::Wait(w) => match &w.kind {
                WaitKind::Time(x) | WaitKind::Until(x) => inner(x),
                WaitKind::First(arms) => arms.iter().find_map(|a| {
                    let t = match &a.trigger {
                        Trigger::Time(x) | Trigger::Until(x) => inner(x),
                        Trigger::Call(c) => match &c.kind {
                            ExprKind::Call { args, .. } => args.iter().find_map(inner),
                            _ => None,
                        },
                    };
                    t.or_else(|| misplaced_site(&a.stmts))
                        .or_else(|| a.value.as_ref().and_then(top))
                }),
            },
            ExprKind::Call {
                waits: Some(_),
                args,
                ..
            } => args.iter().find_map(inner),
            _ => sub(e),
        }
    }
    for s in stmts {
        let found = match s {
            Stmt::Let { init, .. } => top(init),
            Stmt::Assign { value, .. } => top(value),
            Stmt::Expr(e) => top(e),
            Stmt::Return { value, .. } => value.as_ref().and_then(top),
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => inner(cond)
                .or_else(|| misplaced_site(then))
                .or_else(|| misplaced_site(otherwise)),
            Stmt::While { cond, body, .. } => inner(cond).or_else(|| misplaced_site(body)),
            Stmt::For { items, body, .. } => items
                .iter()
                .find_map(inner)
                .or_else(|| misplaced_site(body)),
            Stmt::Defer { .. } => None,
            Stmt::Server { body, .. } => misplaced_site(body),
            Stmt::IfLet {
                value,
                then,
                otherwise,
                ..
            } => inner(value)
                .or_else(|| misplaced_site(then))
                .or_else(|| misplaced_site(otherwise)),
            Stmt::Emit { .. } | Stmt::Fail { .. } => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Each direct child expression of `e` that is worked out as part of `e` itself, in
/// order: its operands, arguments and the like. What stands in a block of `e` (a
/// `match` arm, a branch of a value `if`, a `wait first` arm, the way out of a
/// `??`) and a wait's own time or condition are left to the caller, which knows
/// what a block means to it.
///
/// Every other kind goes through the typed tree's one exhaustive list
/// (`thir::children`), so a new kind of expression cannot be missed here: it does
/// not compile until that list says what it holds.
fn each_child<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    match &e.kind {
        ExprKind::Match { scrutinee, .. } => f(scrutinee),
        ExprKind::If { cond, .. } => f(cond),
        ExprKind::OrExit { value, .. } | ExprKind::OptExit { value, .. } => f(value),
        ExprKind::Wait(_) => {}
        _ => patina_sema::thir::children(e, f, &mut |_| {}),
    }
}

/// A site as the walk meets it: its name, range, position, the loops around it and
/// the hidden values its frame keeps.
type WalkSite = (String, TextRange, u32, Vec<usize>, Vec<Live>);

/// The liveness walk: positions of reads, declarations, scope ends, loops and
/// sites, in the order lowering meets them.
struct Walk<'a> {
    body: &'a TypedBody,
    pos: u32,
    /// Each local's declaration and scope end.
    decl: BTreeMap<LocalId, (u32, u32)>,
    reads: Vec<(Live, u32)>,
    /// Open blocks: the locals and hidden values declared in each, and the reads
    /// their `defer`s will make at the block's end.
    scopes: Vec<(Vec<Live>, Vec<Live>)>,
    /// Open loops (their start), and each loop's span once closed.
    open_loops: Vec<usize>,
    loops: Vec<(u32, u32)>,
    /// Hidden values: declared when, in scope until.
    hidden: BTreeMap<Hidden, (u32, u32)>,
    sites: Vec<WalkSite>,
    /// Each `for` loop's variable, for naming its place in a layout.
    for_names: BTreeMap<u32, String>,
}

impl Walk<'_> {
    fn tick(&mut self) -> u32 {
        self.pos += 1;
        self.pos
    }

    fn read(&mut self, l: Live) {
        let p = self.tick();
        self.reads.push((l, p));
    }

    fn declare(&mut self, l: Live) {
        let p = self.tick();
        match l {
            Live::Local(id) => {
                self.decl.insert(id, (p, u32::MAX));
            }
            Live::Hidden(h) => {
                self.hidden.insert(h, (p, u32::MAX));
            }
        }
        if let Some(s) = self.scopes.last_mut() {
            s.0.push(l);
        }
    }

    fn open(&mut self) {
        self.scopes.push((Vec::new(), Vec::new()));
    }

    fn close(&mut self) {
        let (declared, deferred) = self.scopes.pop().unwrap_or_default();
        // A block's `defer`s run at its end: their reads happen there.
        for r in deferred {
            self.read(r);
        }
        let end = self.tick();
        for l in declared {
            match l {
                Live::Local(id) => {
                    if let Some(d) = self.decl.get_mut(&id) {
                        d.1 = end;
                    }
                }
                Live::Hidden(h) => {
                    if let Some(d) = self.hidden.get_mut(&h) {
                        d.1 = end;
                    }
                }
            }
        }
    }

    fn loop_start(&mut self) {
        let p = self.tick();
        self.loops.push((p, u32::MAX));
        self.open_loops.push(self.loops.len() - 1);
    }

    fn loop_end(&mut self) {
        let p = self.tick();
        if let Some(i) = self.open_loops.pop() {
            self.loops[i].1 = p;
        }
    }

    fn site(&mut self, name: String, range: TextRange, extra: Vec<Live>) {
        let p = self.tick();
        self.sites
            .push((name, range, p, self.open_loops.clone(), extra));
    }

    fn block(&mut self, stmts: &[Stmt]) {
        self.open();
        for s in stmts {
            self.stmt(s);
        }
        self.close();
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { local, init, .. } => {
                self.expr(init);
                self.declare(Live::Local(*local));
            }
            Stmt::Assign {
                place, op, value, ..
            } => {
                self.expr(value);
                if let (Some(_), patina_sema::thir::Place::Local(id)) = (op, place) {
                    self.read(Live::Local(*id));
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                self.expr(cond);
                self.block(then);
                self.block(otherwise);
            }
            Stmt::Expr(e) => self.expr(e),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Stmt::Emit { .. } | Stmt::Fail { .. } => {}
            Stmt::While { cond, body, .. } => {
                self.loop_start();
                self.expr(cond);
                self.block(body);
                self.loop_end();
            }
            Stmt::For {
                local,
                items,
                body,
                range,
            } => {
                let j = range.start;
                self.for_names
                    .insert(j, self.body.local(*local).name.clone());
                self.open();
                self.declare(Live::Hidden(Hidden::ForIndex(j)));
                self.loop_start();
                self.read(Live::Hidden(Hidden::ForIndex(j)));
                for x in items {
                    self.expr(x);
                }
                self.open();
                self.declare(Live::Local(*local));
                for st in body {
                    self.stmt(st);
                }
                self.close();
                self.read(Live::Hidden(Hidden::ForIndex(j)));
                self.loop_end();
                self.close();
            }
            Stmt::Defer { body, range } => {
                let d = range.start;
                self.declare(Live::Hidden(Hidden::Defer(d)));
                // The body's reads happen when the block ends.
                let mut reads = Vec::new();
                let before = self.reads.len();
                self.block(body);
                for (l, _) in self.reads.drain(before..) {
                    reads.push(l);
                }
                reads.push(Live::Hidden(Hidden::Defer(d)));
                if let Some(sc) = self.scopes.last_mut() {
                    sc.1.extend(reads);
                }
            }
            Stmt::IfLet {
                local,
                value,
                then,
                otherwise,
                ..
            } => {
                self.expr(value);
                self.open();
                self.declare(Live::Local(*local));
                for st in then {
                    self.stmt(st);
                }
                self.close();
                self.block(otherwise);
            }
            Stmt::Server { body, .. } => self.block(body),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Local(id) => self.read(Live::Local(*id)),
            ExprKind::Wait(w) => match &w.kind {
                WaitKind::Time(x) => {
                    self.expr(x);
                    self.site(w.site.clone(), e.range, Vec::new());
                }
                WaitKind::Until(x) => {
                    // Checked before pausing and at each resume: a loop round it.
                    self.loop_start();
                    self.expr(x);
                    self.site(w.site.clone(), e.range, Vec::new());
                    self.loop_end();
                }
                WaitKind::First(arms) => {
                    let k = e.range.start;
                    let mut extra = Vec::new();
                    for (a, arm) in arms.iter().enumerate() {
                        match &arm.trigger {
                            Trigger::Time(x) => {
                                self.expr(x);
                                extra.push(Live::Hidden(Hidden::RaceDue(k, a as u32)));
                            }
                            Trigger::Call(c) => {
                                if let ExprKind::Call { args, .. } = &c.kind {
                                    for x in args {
                                        self.expr(x);
                                    }
                                }
                                extra.push(Live::Hidden(Hidden::RaceAt(k)));
                                extra.push(Live::Hidden(Hidden::RaceEvery(k)));
                            }
                            Trigger::Until(_) => {}
                        }
                    }
                    self.loop_start();
                    self.site(w.site.clone(), e.range, extra);
                    for arm in arms {
                        if let Trigger::Until(x) = &arm.trigger {
                            self.expr(x);
                        }
                    }
                    self.loop_end();
                    for arm in arms {
                        self.open();
                        for st in &arm.stmts {
                            self.stmt(st);
                        }
                        if let Some(v) = &arm.value {
                            self.expr(v);
                        }
                        self.close();
                    }
                }
            },
            ExprKind::Call {
                waits: Some(name),
                args,
                ..
            } => {
                for x in args {
                    self.expr(x);
                }
                self.site(name.clone(), e.range, Vec::new());
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    self.open();
                    if let patina_sema::thir::Pat::Ok(Some(id)) = a.pat {
                        self.declare(Live::Local(id));
                    }
                    for st in &a.stmts {
                        self.stmt(st);
                    }
                    if let Some(v) = &a.value {
                        self.expr(v);
                    }
                    self.close();
                }
            }
            ExprKind::If {
                cond,
                then,
                then_value,
                otherwise,
                else_value,
            } => {
                self.expr(cond);
                self.open();
                for st in then {
                    self.stmt(st);
                }
                self.expr(then_value);
                self.close();
                self.open();
                for st in otherwise {
                    self.stmt(st);
                }
                self.expr(else_value);
                self.close();
            }
            ExprKind::OptChain { value, local, then } => {
                self.expr(value);
                self.open();
                self.declare(Live::Local(*local));
                self.expr(then);
                self.close();
            }
            ExprKind::OrExit { value, exit } | ExprKind::OptExit { value, exit } => {
                self.expr(value);
                self.stmt(exit);
            }
            _ => {}
        }
        // Children of the remaining kinds, in order.
        if !matches!(
            e.kind,
            ExprKind::Local(_)
                | ExprKind::Wait(_)
                | ExprKind::Call { waits: Some(_), .. }
                | ExprKind::Match { .. }
                | ExprKind::If { .. }
                | ExprKind::OptChain { .. }
                | ExprKind::OrExit { .. }
                | ExprKind::OptExit { .. }
        ) {
            let mut kids: Vec<&Expr> = Vec::new();
            each_child(e, &mut |c| kids.push(c));
            for c in kids {
                self.expr(c);
            }
        }
    }
}

/// The sites of a resumable body, with what each keeps.
pub fn analyze(body: &TypedBody) -> Analysis {
    let mut w = Walk {
        body,
        pos: 0,
        decl: BTreeMap::new(),
        reads: Vec::new(),
        scopes: Vec::new(),
        open_loops: Vec::new(),
        loops: Vec::new(),
        hidden: BTreeMap::new(),
        sites: Vec::new(),
        for_names: BTreeMap::new(),
    };
    w.open();
    for p in &body.params {
        w.declare(Live::Local(*p));
    }
    for s in &body.stmts {
        w.stmt(s);
    }
    w.close();

    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    let mut sites = Vec::new();
    for (name, range, at, loops, extra) in &w.sites {
        let n = seen.entry(name.clone()).or_insert(0);
        *n += 1;
        let unique = if *n == 1 {
            name.clone()
        } else {
            format!("{name}#{n}")
        };
        let in_loop = |p: u32| {
            loops
                .iter()
                .any(|&i| w.loops[i].0 <= p && p <= w.loops[i].1)
        };
        let mut live: Vec<Live> = Vec::new();
        for (id, (d, end)) in &w.decl {
            if *d < *at && *at < *end {
                let l = Live::Local(*id);
                let read_after = w
                    .reads
                    .iter()
                    .any(|(x, p)| *x == l && (*p > *at || in_loop(*p)));
                if read_after {
                    live.push(l);
                }
            }
        }
        for (h, (d, end)) in &w.hidden {
            if *d < *at && *at < *end {
                live.push(Live::Hidden(*h));
            }
        }
        live.extend(extra.iter().copied());
        live.sort();
        live.dedup();
        let mut h = FNV_OFFSET;
        for l in &live {
            let text = match l {
                Live::Local(id) => {
                    let local = body.local(*id);
                    format!("{}:{:?};", local.name, local.ty)
                }
                // A compiler-made value by what it belongs to, never by where
                // that stands: its place among the kept ones is its order here.
                Live::Hidden(Hidden::ForIndex(j)) => format!(
                    "for {}:index;",
                    w.for_names.get(j).cloned().unwrap_or_default()
                ),
                Live::Hidden(Hidden::Defer(_)) => "defer:reached;".to_string(),
                Live::Hidden(Hidden::RaceDue(_, a)) => format!("race arm {a}:due;"),
                Live::Hidden(Hidden::RaceAt(_)) => "race call:due;".to_string(),
                Live::Hidden(Hidden::RaceEvery(_)) => "race call:every tick;".to_string(),
            };
            h = fnv1a(text.as_bytes(), h);
        }
        sites.push(SiteInfo {
            id: site_id(&body.qualified, &unique),
            name: unique,
            layout: h,
            live,
            range: *range,
        });
    }
    debug_assert!(
        sites
            .windows(2)
            .all(|p| p[0].range.start < p[1].range.start),
        "sites are numbered in source order"
    );
    Analysis { sites }
}
