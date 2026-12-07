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
//! round again).
//!
//! A site's **id** and **layout** are made of names only, so an edit to other lines,
//! or a newer compiler, keeps them (decisions M4; calls C and D of the 2026-11-11
//! review):
//!
//! - A site is named by what it says: `wait 1s`, `Kh.count_down()`,
//!   `wait first { Kh.hold() | patience }`. Sites of one function that say the same
//!   are a **group**; the id hashes the function, the name, and the site's place in
//!   its group **with the group's size** ([`site_id`]). Adding or removing a wait
//!   of some text therefore changes the id of every wait of that text, and the
//!   engine finishes calls paused at them on the old code rather than resume one
//!   at a neighbour that now carries its old number.
//! - The layout hashes what the frame keeps, in order: each local's name and its
//!   type spelled out by name ([`type_text`]: an enum is its name and its cases'
//!   names), and each compiler-made value by what it belongs to (`for n:index`,
//!   `defer:reached`). No index the compiler made up and no place in the file is in
//!   it.
//! - A resumed call whose frame is none of its function's sites fails the run. It
//!   never runs from the function's first line.

use std::collections::BTreeMap;

use patina_host::{FNV_OFFSET, fnv1a};
use patina_sema::thir::{self, Expr, ExprKind, LocalId, Stmt, Trigger, WaitKind};
use patina_sema::{Ty, TypedBody};
use patina_syntax::TextRange;

use crate::lower::Names;

/// A value a frame keeps that the source doesn't name: compiler-made locals. Each
/// belongs to a statement (or a `wait first`), named here by where that starts in
/// the file: two statements of one kind never start at the same place. The place is
/// only a name inside one build; a frame's layout names these values by what they
/// belong to instead ([`analyze`]), so an edit elsewhere keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Hidden {
    /// Which item of the `for` loop is next.
    ForIndex(u32),
    /// The `for` loop's item `k`, worked out before the first pass: every item
    /// that is not a literal has one (a literal is the same whenever it is read).
    ForItem(u32, u32),
    /// Whether the `defer` has been reached (and not yet run).
    Defer(u32),
    /// A `wait first`: the tick its time arm `a` is due.
    RaceDue(u32, u32),
    /// A `wait first` racing a call: the tick the call's wait is due (-1 for none)
    /// and whether it waits every tick.
    RaceAt(u32),
    RaceEvery(u32),
    /// A `wait first` racing two calls or more [O4]: for its call arm `a`, the
    /// tick the call's wait is due (-1 for none), whether it waits on anything
    /// else (every tick, a watch, an event), where its frames are among the race's
    /// paused calls on the task's stack (-1: not paused), and how many they are.
    RaceCallAt(u32, u32),
    RaceCallEvery(u32, u32),
    RaceCallPos(u32, u32),
    RaceCallFrames(u32, u32),
    /// An event wait [I4c]: the lasting id of the entity it is about (an entity
    /// value), and the tick its `at_most:` runs out.
    EventOn(u32),
    EventDue(u32),
    /// A `wait first`'s event arm `a` about an entity value: its lasting id.
    RaceEventOn(u32, u32),
    /// A call of a dependency's function that waits: the signal key its result
    /// comes on [X4, M3; crossmod-1 W].
    CallKey(u32),
    /// A fill waited for: the engine's job id [B6; world-fill].
    FillJob(u32),
}

/// The compiler-made values every body has, waiting or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slots<'s> {
    /// Each `for` loop, by where its statement starts.
    pub fors: Vec<u32>,
    /// Each item of a `for` loop that needs a slot ([`Hidden::ForItem`]): the loop,
    /// the item's place in the list, its type.
    pub for_items: Vec<(u32, u32, Ty)>,
    /// Each `defer`, by where its statement starts, with its body: lowering runs
    /// the body at each way out of the `defer`'s block, and finds it here.
    pub defers: Vec<(u32, &'s [Stmt])>,
}

/// A value written out, which is the same whenever it is read and does nothing:
/// a loop need not keep it.
pub fn is_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Asset(_)
        | ExprKind::EnumCase(..)
        | ExprKind::None => true,
        ExprKind::Some(x) => is_literal(x),
        // A negative number written out (`-1`): the checker gives it as a
        // negation of the literal (criterion 4's C08, a loop item kept in the
        // frame only because it was written with a minus).
        ExprKind::Unary(patina_sema::thir::UnOp::Neg, x) => {
            matches!(x.kind, ExprKind::Int(_) | ExprKind::Float(_))
        }
        _ => false,
    }
}

/// Every `for` and `defer` of a body, wherever it stands: in a block, a `match`
/// arm, a branch of a value `if`, a `return`'s value, another `defer`.
pub fn slots(stmts: &[Stmt]) -> Slots<'_> {
    use patina_sema::thir::Node;
    let mut out = Slots::default();
    patina_sema::thir::walk(stmts, &mut |n| {
        match n {
            Node::Stmt(Stmt::For { range, items, .. }) => {
                out.fors.push(range.start);
                for (k, item) in items.iter().enumerate() {
                    if !is_literal(item) {
                        out.for_items.push((range.start, k as u32, item.ty));
                    }
                }
            }
            Node::Stmt(Stmt::Defer { range, body }) => out.defers.push((range.start, body)),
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

/// The engine's number for a site of function `qualified`: the site named `name`
/// (what it says), the `nth` of the `of` sites of that name in the function (from
/// 1). The group's size is part of every member's id (call C).
pub fn site_id(qualified: &str, name: &str, nth: u32, of: u32) -> u32 {
    fnv1a(
        format!("{qualified}/{name}#{nth}/{of}").as_bytes(),
        FNV_OFFSET,
    ) as u32
}

/// The start of a started function: its frame holds the arguments.
pub const START_SITE: &str = "start";

/// The engine's number for the start of function `qualified`.
pub fn start_site_id(qualified: &str) -> u32 {
    fnv1a(format!("{qualified}/{START_SITE}").as_bytes(), FNV_OFFSET) as u32
}

/// The layout of a function's start: its parameters' types.
pub fn start_layout(params: &[Ty], names: &Names) -> u64 {
    let mut h = FNV_OFFSET;
    for t in params {
        h = fnv1a(format!("{};", type_text(names, *t)).as_bytes(), h);
    }
    h
}

/// A type spelled out by name, for a layout: what a frame's bytes mean depends on
/// exactly this text. An enum is its name and its cases' names in order (a case
/// is kept as its place among them); a struct its fields; nothing is a number the
/// compiler made up (call D).
pub fn type_text(names: &Names, ty: Ty) -> String {
    let named = |list: &[String], i: u16, what: &str| match list.get(i as usize) {
        Some(n) => format!("{what} {n}"),
        None => format!("{what} #{i}"),
    };
    let fields = |fields: &[(String, Ty)]| {
        fields
            .iter()
            .map(|(n, t)| format!("{n}:{}", type_text(names, *t)))
            .collect::<Vec<_>>()
            .join(",")
    };
    match ty {
        Ty::Enum(e) => match names.enums.get(e as usize) {
            Some((n, cases)) => format!("enum {n}{{{}}}", cases.join(",")),
            None => format!("enum #{e}"),
        },
        Ty::Struct(st) => format!("struct {}{{{}}}", st.name, fields(&st.fields)),
        Ty::Payload(p) => format!(
            "enum {}{{{}}}",
            p.name,
            p.cases
                .iter()
                .map(|(c, f)| format!("{c}({})", fields(f)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        // A layout the host keeps its own way says how (Manifold's hit, which
        // carries the region of the rig it hit: a frame kept before it had one is
        // not one of these).
        Ty::Host(h) if h.repr.layout().is_some_and(|l| l.kept_note.is_some()) => format!(
            "{} as {:?} {}",
            named(&names.host_types, h.id, "host"),
            h.repr,
            h.repr
                .layout()
                .and_then(|l| l.kept_note.clone())
                .unwrap_or_default()
        ),
        Ty::Host(h)
            if matches!(
                h.repr,
                patina_sema::Repr::Entity | patina_sema::Repr::EntityName
            ) =>
        {
            format!(
                "{} as {:?} by id",
                named(&names.host_types, h.id, "host"),
                h.repr
            )
        }
        // An entity is kept by its lasting id alone (it was once its handle too:
        // a frame of that shape is not one of these); a player likewise. The time
        // of day says its own name.
        Ty::Host(h) if h.repr.name().is_some() => match h.repr {
            patina_sema::Repr::Clock(n) => n.to_string(),
            _ => format!("{} by id", ty),
        },
        // How a host type is carried is part of what its bytes mean.
        Ty::Host(h) => format!("{} as {:?}", named(&names.host_types, h.id, "host"), h.repr),
        Ty::Component(c) => named(&names.components, c, "component"),
        Ty::Conserved(a) => named(&names.conserved, a, "amount"),
        Ty::Trait(t) => named(&names.traits, t, "trait"),
        Ty::Thing(t) => format!("{} found", named(&names.traits, t, "trait")),
        Ty::Remote(c) => format!(
            "{} by id",
            named(&names.components, c, "component on an entity")
        ),
        Ty::Opt(t) => format!("{}?", type_text(names, *t)),
        // A list by what it holds, each item as it is kept [lang-core-2].
        Ty::List(t) => format!("[{}]", type_text(names, *t)),
        Ty::Map(kv) => format!("[{}: {}]", type_text(names, kv.0), type_text(names, kv.1)),
        // The built-in types say their own names.
        other => other.to_string(),
    }
}

/// The first wait, or call that waits, anywhere inside `e`: in an operand, an
/// argument, or a block of it at any depth.
fn first_site(e: &Expr) -> Option<TextRange> {
    match &e.kind {
        ExprKind::Wait(_)
        | ExprKind::Call { waits: Some(_), .. }
        | ExprKind::RemoteCall { waits: Some(_), .. } => Some(e.range),
        _ => {
            // One answer for both callbacks (an expression, a block).
            let found = std::cell::Cell::new(None);
            thir::children(
                e,
                &mut |c| {
                    if found.get().is_none() {
                        found.set(first_site(c));
                    }
                },
                &mut |l| {
                    if found.get().is_none() {
                        found.set(first_site_in(l));
                    }
                },
            );
            found.get()
        }
    }
}

/// [`first_site`] for a list of statements.
fn first_site_in(stmts: &[Stmt]) -> Option<TextRange> {
    let found = std::cell::Cell::new(None);
    for s in stmts {
        thir::stmt_children(
            s,
            &mut |c| {
                if found.get().is_none() {
                    found.set(first_site(c));
                }
            },
            &mut |l| {
                if found.get().is_none() {
                    found.set(first_site_in(l));
                }
            },
        );
        if found.get().is_some() {
            break;
        }
    }
    found.get()
}

/// Whether `e` is a host job waited for (`wait world.fill(…)`), whose failure is
/// handled where it stands (`??`, `match`) [world-fill].
pub fn is_job_wait(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Wait(w) if matches!(w.kind, WaitKind::Job(_)))
}

/// Whether `e` is a wait, or a call that waits, whose value a `??` right after it
/// handles: `wait arrow.landed ?? return`, `slow() ?? 0`. `??` after a wait applies
/// to what the wait gives, in every form [decided by the owner, 2026-11-20].
pub fn is_handled_wait(e: &Expr) -> bool {
    matches!(
        &e.kind,
        ExprKind::Wait(_)
            | ExprKind::Call { waits: Some(_), .. }
            | ExprKind::RemoteCall { waits: Some(_), .. }
    )
}

/// Where a wait may stand: at the top of a statement (`wait 1s`, `count_down()`,
/// `let x = wait first {…}`, `total += slow()`, `return slow()`), in a block, or
/// at the top of an arm of a `match` or a `wait first` that is itself at the top of
/// a statement. The first wait that stands anywhere else, for the checker's error
/// (P0811): lowering makes a function that waits resume by statement, so a wait in
/// the middle of one (an operand, an argument, a condition, a loop's item, a
/// struct literal's value, a field's base, a branch of an `if` used as a value, the
/// way out of a `??`) has nowhere to come back to.
///
/// A wait in a `defer` is the checker's own error (P0805) and is not looked for
/// here.
pub fn misplaced_site(stmts: &[Stmt]) -> Option<TextRange> {
    // `e` is at a statement's top (or is the value of an arm that is).
    fn top(e: &Expr) -> Option<TextRange> {
        match &e.kind {
            // A fill's `??` or `match` [world-fill]: out of line, so this frame stays
            // what a level of nesting costs (call K).
            ExprKind::OrElse { value: x, .. }
            | ExprKind::OrExit { value: x, .. }
            | ExprKind::Match { scrutinee: x, .. }
                if is_job_wait(x) =>
            {
                fill_top(e)
            }
            // `wait x ?? d`, `wait x ?? return`, `slow() ?? d`: the wait at the top,
            // then the `??` on what it gives, with no wait of its own.
            ExprKind::OrElse { value: x, .. }
            | ExprKind::OrExit { value: x, .. }
            | ExprKind::OptOr { value: x, .. }
            | ExprKind::OptExit { value: x, .. }
                if is_handled_wait(x) =>
            {
                fill_top(e)
            }
            ExprKind::Wait(w) => match &w.kind {
                WaitKind::Job(_) => fill_top(e),
                WaitKind::Time(x) | WaitKind::Until(x) => first_site(x),
                WaitKind::Event(ev) => ev.on.iter().chain(&ev.limit).find_map(first_site),
                WaitKind::First(arms) => arms.iter().find_map(|a| {
                    let t = match &a.trigger {
                        Trigger::Time(x) | Trigger::Until(x) => first_site(x),
                        Trigger::Event(ev) => ev.on.as_ref().and_then(first_site),
                        Trigger::Call(c) => match &c.kind {
                            ExprKind::Call { args, .. } => args.iter().find_map(first_site),
                            _ => first_site(c),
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
            }
            | ExprKind::RemoteCall {
                waits: Some(_),
                args,
                ..
            } => args.iter().find_map(first_site),
            ExprKind::Match { scrutinee, arms } => first_site(scrutinee).or_else(|| {
                arms.iter().find_map(|a| {
                    misplaced_site(&a.stmts).or_else(|| a.value.as_ref().and_then(top))
                })
            }),
            // Anything else holds no wait at all: not in an operand, and not in a
            // block of its own (a value `if`'s branches, the way out of a `??`).
            _ => first_site(e),
        }
    }
    // `wait world.fill(…)`, at the top, its area and block worked out with no wait;
    // `?? d` and `?? return` after it with none of their own; a `match` over it
    // whose arms don't wait [world-fill].
    #[inline(never)]
    fn fill_top(e: &Expr) -> Option<TextRange> {
        match &e.kind {
            ExprKind::OrElse { value, default } | ExprKind::OptOr { value, default } => {
                top(value).or_else(|| first_site(default))
            }
            ExprKind::OrExit { value, exit } | ExprKind::OptExit { value, exit } => {
                top(value).or_else(|| misplaced_site(std::slice::from_ref(&**exit)))
            }
            ExprKind::Match { scrutinee, arms } => top(scrutinee).or_else(|| {
                arms.iter().find_map(|a| {
                    first_site_in(&a.stmts).or_else(|| a.value.as_ref().and_then(first_site))
                })
            }),
            ExprKind::Wait(w) => match &w.kind {
                WaitKind::Job(call) => match &call.kind {
                    ExprKind::HostCall { args, .. } => args.iter().find_map(first_site),
                    _ => first_site(call),
                },
                _ => None,
            },
            _ => None,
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
            } => first_site(cond)
                .or_else(|| misplaced_site(then))
                .or_else(|| misplaced_site(otherwise)),
            Stmt::While {
                cond, body, step, ..
            } => first_site(cond)
                .or_else(|| misplaced_site(body))
                .or_else(|| misplaced_site(step)),
            Stmt::For { items, body, .. } => items
                .iter()
                .find_map(first_site)
                .or_else(|| misplaced_site(body)),
            Stmt::ForIn { list, body, .. } => first_site(list).or_else(|| misplaced_site(body)),
            // A map's key is worked out with no wait in it; its new value may be a
            // call that waits, as an assignment's may.
            Stmt::MapSet { key, value, .. } => first_site(key).or_else(|| top(value)),
            Stmt::ForMap { body, .. } => misplaced_site(body),
            Stmt::ForMapAt { map, body, .. } => first_site(map).or_else(|| misplaced_site(body)),
            Stmt::Defer { .. } => None,
            Stmt::Context { body, .. } => misplaced_site(body),
            Stmt::IfLet {
                value,
                then,
                otherwise,
                ..
            } => first_site(value)
                .or_else(|| misplaced_site(then))
                .or_else(|| misplaced_site(otherwise)),
            Stmt::Emit { .. } | Stmt::Fail { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {
                None
            }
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
    /// Each kept item's type ([`Hidden::ForItem`]).
    for_item_tys: BTreeMap<(u32, u32), Ty>,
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

    /// `wait world.fill(…)`: its area and block worked out when the fill starts, and
    /// the job it gives kept [world-fill]. Out of line (call K).
    #[inline(never)]
    fn fill_site(&mut self, call: &Expr, name: &str, range: TextRange) {
        self.expr(call);
        self.site(
            name.to_string(),
            range,
            vec![Live::Hidden(Hidden::FillJob(range.start))],
        );
    }

    fn site(&mut self, name: String, range: TextRange, extra: Vec<Live>) {
        let p = self.tick();
        self.sites
            .push((name, range, p, self.open_loops.clone(), extra));
    }

    /// The statements of a block of code, in a scope of their own.
    fn statements(&mut self, stmts: &[Stmt]) {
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
                self.statements(then);
                self.statements(otherwise);
            }
            Stmt::Expr(e) => self.expr(e),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            // What an event carries is read here: a value it names after a wait
            // must be kept across it. (A failing function can't wait, P0807, but
            // a failure's values are read here all the same.)
            Stmt::Emit { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            Stmt::Fail { values, .. } => {
                for v in values {
                    self.expr(v);
                }
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::While {
                cond, body, step, ..
            } => {
                self.loop_start();
                self.expr(cond);
                self.statements(body);
                for st in step {
                    self.stmt(st);
                }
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
                // The items are worked out once, before the first pass (call A):
                // what they read is read here, and what they came to is the loop's
                // own to keep.
                for x in items {
                    self.expr(x);
                }
                self.open();
                self.declare(Live::Hidden(Hidden::ForIndex(j)));
                for (k, x) in items.iter().enumerate() {
                    if !is_literal(x) {
                        self.for_item_tys.insert((j, k as u32), x.ty);
                        self.declare(Live::Hidden(Hidden::ForItem(j, k as u32)));
                    }
                }
                self.loop_start();
                self.read(Live::Hidden(Hidden::ForIndex(j)));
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
            // A loop over a list holds no wait (the checker refuses one inside it:
            // the list is this run's alone), so nothing of the loop itself is kept.
            Stmt::ForIn {
                local, list, body, ..
            } => {
                self.expr(list);
                self.loop_start();
                self.open();
                self.declare(Live::Local(*local));
                for st in body {
                    self.stmt(st);
                }
                self.close();
                self.loop_end();
            }
            // The new value first, then the key: the key is read once the value
            // is in hand, as an assignment's place is.
            Stmt::MapSet { key, value, .. } => {
                self.expr(value);
                self.expr(key);
            }
            // A loop over a map holds no wait either.
            Stmt::ForMapAt {
                key,
                value,
                map,
                body,
                ..
            } => {
                self.expr(map);
                self.loop_start();
                self.open();
                self.declare(Live::Local(*key));
                self.declare(Live::Local(*value));
                for st in body {
                    self.stmt(st);
                }
                self.close();
                self.loop_end();
            }
            Stmt::ForMap {
                key, value, body, ..
            } => {
                self.loop_start();
                self.open();
                self.declare(Live::Local(*key));
                self.declare(Live::Local(*value));
                for st in body {
                    self.stmt(st);
                }
                self.close();
                self.loop_end();
            }
            Stmt::Defer { body, range } => {
                let d = range.start;
                self.declare(Live::Hidden(Hidden::Defer(d)));
                // The body's reads happen when the block ends.
                let mut reads = Vec::new();
                let before = self.reads.len();
                self.statements(body);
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
                self.statements(otherwise);
            }
            Stmt::Context { body, .. } => self.statements(body),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Local(id) => self.read(Live::Local(*id)),
            // A list or a map a local holds, read and changed through its name: the
            // local is read here, so a wait before it keeps it [lang-core-2].
            ExprKind::ListAdd { local, .. } | ExprKind::MapPut { local, .. } => {
                self.read(Live::Local(*local))
            }
            ExprKind::ListEdit {
                place: patina_sema::thir::Place::Local(id),
                ..
            }
            | ExprKind::MapAt {
                home: patina_sema::thir::MapHome::Local(id),
                ..
            } => self.read(Live::Local(*id)),
            ExprKind::Wait(w) => match &w.kind {
                WaitKind::Time(x) => {
                    self.expr(x);
                    self.site(w.site.clone(), e.range, Vec::new());
                }
                WaitKind::Job(call) => self.fill_site(call, &w.site, e.range),
                WaitKind::Event(ev) => {
                    // Worked out when the wait starts and kept: the entity's lasting
                    // id and when the limit runs out.
                    let k = e.range.start;
                    let mut extra = Vec::new();
                    if let Some(x) = &ev.on {
                        self.expr(x);
                        extra.push(Live::Hidden(Hidden::EventOn(k)));
                    }
                    if let Some(x) = &ev.limit {
                        self.expr(x);
                        extra.push(Live::Hidden(Hidden::EventDue(k)));
                    }
                    self.site(w.site.clone(), e.range, extra);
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
                    let calls = arms
                        .iter()
                        .filter(|a| matches!(a.trigger, Trigger::Call(_)))
                        .count();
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
                                if calls > 1 {
                                    let a = a as u32;
                                    extra.push(Live::Hidden(Hidden::RaceCallAt(k, a)));
                                    extra.push(Live::Hidden(Hidden::RaceCallEvery(k, a)));
                                    extra.push(Live::Hidden(Hidden::RaceCallPos(k, a)));
                                    extra.push(Live::Hidden(Hidden::RaceCallFrames(k, a)));
                                } else {
                                    extra.push(Live::Hidden(Hidden::RaceAt(k)));
                                    extra.push(Live::Hidden(Hidden::RaceEvery(k)));
                                }
                            }
                            Trigger::Until(_) => {}
                            Trigger::Event(ev) => {
                                if let Some(x) = &ev.on {
                                    self.expr(x);
                                    extra.push(Live::Hidden(Hidden::RaceEventOn(k, a as u32)));
                                }
                            }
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
            // A dependency's function that waits: the entity it is called on and
            // its arguments, then the site, which keeps the key the result comes
            // on [crossmod-1 W].
            ExprKind::RemoteCall {
                entity,
                waits: Some(name),
                args,
                ..
            } => {
                self.expr(entity);
                for x in args {
                    self.expr(x);
                }
                self.site(
                    name.clone(),
                    e.range,
                    vec![Live::Hidden(Hidden::CallKey(e.range.start))],
                );
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    self.open();
                    // The names the arm's pattern gives values to.
                    match &a.pat {
                        patina_sema::thir::Pat::Ok(Some(id))
                        | patina_sema::thir::Pat::Narrowed(Some(id))
                        | patina_sema::thir::Pat::Bind(Some(id)) => self.declare(Live::Local(*id)),
                        patina_sema::thir::Pat::CaseOf { binds, .. } => {
                            for id in binds.iter().flatten() {
                                self.declare(Live::Local(*id));
                            }
                        }
                        _ => {}
                    }
                    // A nested pattern's names [C18].
                    for st in &a.binds {
                        self.stmt(st);
                    }
                    if let Some(g) = &a.guard {
                        self.expr(g);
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
                | ExprKind::RemoteCall { waits: Some(_), .. }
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
pub fn analyze(body: &TypedBody, names: &Names) -> Analysis {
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
        for_item_tys: BTreeMap::new(),
    };
    w.open();
    for p in &body.params {
        w.declare(Live::Local(*p));
    }
    for s in &body.stmts {
        w.stmt(s);
    }
    w.close();

    // How many sites say each thing: a group's size is part of its members' ids.
    let mut group: BTreeMap<&str, u32> = BTreeMap::new();
    for (name, ..) in &w.sites {
        *group.entry(name.as_str()).or_insert(0) += 1;
    }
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
        let id = site_id(&body.qualified, name, *n, group[name.as_str()]);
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
                    format!("{}:{};", local.name, type_text(names, local.ty))
                }
                // A compiler-made value by what it belongs to, never by where
                // that stands: its place among the kept ones is its order here.
                Live::Hidden(Hidden::ForIndex(j)) => format!(
                    "for {}:index;",
                    w.for_names.get(j).cloned().unwrap_or_default()
                ),
                Live::Hidden(Hidden::ForItem(j, k)) => format!(
                    "for {}:item {k}:{};",
                    w.for_names.get(j).cloned().unwrap_or_default(),
                    w.for_item_tys
                        .get(&(*j, *k))
                        .map(|t| type_text(names, *t))
                        .unwrap_or_default()
                ),
                Live::Hidden(Hidden::Defer(_)) => "defer:reached;".to_string(),
                Live::Hidden(Hidden::RaceDue(_, a)) => format!("race arm {a}:due;"),
                Live::Hidden(Hidden::RaceAt(_)) => "race call:due;".to_string(),
                Live::Hidden(Hidden::RaceEvery(_)) => "race call:every tick;".to_string(),
                Live::Hidden(Hidden::RaceCallAt(_, a)) => format!("race call {a}:due;"),
                Live::Hidden(Hidden::RaceCallEvery(_, a)) => format!("race call {a}:every tick;"),
                Live::Hidden(Hidden::RaceCallPos(_, a)) => format!("race call {a}:place;"),
                Live::Hidden(Hidden::RaceCallFrames(_, a)) => format!("race call {a}:frames;"),
                Live::Hidden(Hidden::EventOn(_)) => "event:on;".to_string(),
                Live::Hidden(Hidden::EventDue(_)) => "event:due;".to_string(),
                Live::Hidden(Hidden::RaceEventOn(_, a)) => format!("race event {a}:on;"),
                Live::Hidden(Hidden::CallKey(_)) => "call:key;".to_string(),
                Live::Hidden(Hidden::FillJob(_)) => "fill:job;".to_string(),
            };
            h = fnv1a(text.as_bytes(), h);
        }
        sites.push(SiteInfo {
            id,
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
