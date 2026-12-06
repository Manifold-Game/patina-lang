//! What a brain's hooks may do [H3, H4], checked over typed bodies and closed over
//! the functions of the mod they call, as the predicted pass is ([`crate::predict`]).
//!
//! - **A score, a condition and a target compute only** [H3]. The engine calls
//!   them in its `read` mode, often several times a second, and their answer must
//!   not depend on how often. A change is: a var written; `wait`; `emit`; `start`;
//!   a unique value taken, given or made; `fail` (a hook's failure is a trap, not a
//!   reason); a call of a host member the host doesn't admit in `read` mode (what
//!   the compiled code makes counts as the members it calls, and a member no host
//!   builds counts as a change); `random`, whose answer depends on when it is
//!   asked; and a call through a trait, whose verdict no decision gives (C16). A
//!   call on another entity is what its function does: the mod's own function by
//!   its body, another mod's by its surface's word, when the engine runs a call's
//!   callee in `read` mode (`call_on` in `read`, engine E3); without that, every
//!   call on another entity is a change [creatures-1 item 9]. The error is at the
//!   first change in source order: at the change itself when it is in the hook's
//!   body, else at the call that leads to it, naming the function that changes.
//! - **A task** [H4] waits for a time or for a call: `wait until` is refused in one
//!   in this compiler, since a paused task wakes only when its wait is over. And it
//!   starts no task: a task belongs to the brain. Both are found through the calls
//!   it makes too.
//!
//! Each function's verdict (it computes only, or not) is kept: a dependent mod that
//! names one from a brain file sees its signature and the verdict, not its body.

use std::collections::{BTreeMap, BTreeSet};

use patina_syntax::{LineIndex, TextRange};

use crate::brains::{Candidate, HookMember, SlotShape, file_name};
use crate::diag::Diagnostic;
use crate::items::ComponentSig;
use crate::prelude::{HostPrelude, MemberKind};
use crate::thir::{
    AmountOp, ExprKind, MapOp, Node, Place, Stmt, Trigger, TypedBody, WaitKind, walk,
};

/// What a call on another entity is to a score [H3; creatures-1 item 9]: the
/// dependencies' functions, with whether each computes only, and whether the
/// engine runs another mod's callee in `read` mode (`call_on` admitted in `read`,
/// engine E3).
#[derive(Clone, Copy, Debug, Default)]
pub struct Remote<'a> {
    pub deps: &'a [crate::brains::DepFn],
    pub in_read: bool,
}

/// One function's body: component `component`'s function `func`.
pub struct BodyIn<'a> {
    pub component: usize,
    pub func: usize,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// What the pass found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub diagnostics: Vec<Diagnostic>,
    /// The functions that compute only, themselves and through what they call:
    /// `(component, function)`.
    pub computes_only: BTreeSet<(usize, usize)>,
}

/// Something a body does that a hook's place may refuse.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    /// A change [H3], said as a clause: "changes `seen`".
    Change(String),
    /// `random`: its answer depends on when it is asked.
    Random,
    /// A wait; `until` when it waits until something is true.
    Wait { until: bool },
    /// `wait mover.arrived`, or a race with an event arm: a hook's task carries
    /// only a time in its answer [I4c].
    WaitEvent,
    /// `start`.
    Start,
    /// `fail`: a hook's answer can't be one; a struct's function's may [rung 13].
    Fails,
    /// A call of the mod's function: component, function.
    Call(usize, usize),
}

/// Which rule a hook is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    /// A score, a condition or a target: it computes only.
    Computes,
    /// A task: no `wait until`, no `start`.
    Task,
    /// A struct's function that does not act: it may read anything, fail and wait
    /// (refused where it is written, P0815), and change nothing [rung 13, question 1].
    Struct,
}

impl Rule {
    fn refuses(self, act: &Act) -> bool {
        match self {
            Rule::Computes => !matches!(act, Act::Call(..)),
            Rule::Task => matches!(act, Act::Wait { until: true } | Act::WaitEvent | Act::Start),
            Rule::Struct => matches!(act, Act::Change(_) | Act::Random | Act::Start),
        }
    }
}

#[derive(Clone, Debug)]
struct Event {
    act: Act,
    at: TextRange,
    /// The name within `at` a message points at: a host member's or a function's.
    name: Option<String>,
    /// The statement this is the whole of, which a fix removes.
    whole: Option<TextRange>,
}

impl Act {
    /// How a message says it, for one found through a call.
    fn clause(&self) -> String {
        match self {
            Act::Change(what) => what.clone(),
            Act::Random => "asks `random`".into(),
            Act::Wait { until: true } => "waits until something is true".into(),
            Act::Wait { until: false } => "waits".into(),
            Act::WaitEvent => "waits for an event".into(),
            Act::Start => "starts a task".into(),
            Act::Fails => "fails".into(),
            Act::Call(..) => String::new(),
        }
    }
}

/// What body `b` does, in source order.
fn events(
    b: &BodyIn<'_>,
    components: &[ComponentSig],
    prelude: &HostPrelude,
    remote: Remote<'_>,
) -> Vec<Event> {
    let comp = &components[b.component];
    let mut out: Vec<Event> = Vec::new();
    // The statement an expression is the whole of: `beak.drop_here()` on its own.
    let mut whole: Option<(TextRange, TextRange)> = None;
    walk(&b.body.stmts, &mut |n| {
        match n {
            Node::Stmt(s) => {
                whole = match s {
                    Stmt::Expr(e) => Some((e.range, e.range)),
                    _ => None,
                };
                let found = match s {
                    Stmt::Assign {
                        place: Place::Var(i),
                        range,
                        ..
                    } => {
                        let name = &comp.vars[*i].name;
                        let at = TextRange::new(range.start, range.start + name.len() as u32);
                        Some((Act::Change(format!("changes `{name}`")), at, *range))
                    }
                    Stmt::Assign {
                        place: Place::BlockProp(_),
                        range,
                        ..
                    } => Some((Act::Change("changes its block".into()), *range, *range)),
                    Stmt::MapSet { var, range, .. } => Some((
                        Act::Change(format!("changes `{}`", comp.vars[*var].name)),
                        *range,
                        *range,
                    )),
                    Stmt::Emit { name, range, .. } => {
                        Some((Act::Change(format!("emits `{name}`")), *range, *range))
                    }
                    Stmt::Fail { range, .. } => Some((Act::Fails, *range, *range)),
                    _ => None,
                };
                if let Some((act, at, stmt)) = found {
                    out.push(Event {
                        act,
                        at,
                        name: None,
                        whole: Some(stmt),
                    });
                }
            }
            Node::Expr(e) => {
                let mut name = None;
                let act = match &e.kind {
                    ExprKind::Var(i) if e.ty.is_unique() => {
                        Some(Act::Change(format!("takes `{}`", comp.vars[*i].name)))
                    }
                    ExprKind::MapKey {
                        op: MapOp::Remove,
                        var,
                        ..
                    } => Some(Act::Change(format!("changes `{}`", comp.vars[*var].name))),
                    ExprKind::HostCall { binding, .. } => {
                        prelude.binding(*binding).filter(|m| !m.reads).map(|m| {
                            name = Some(m.name.clone());
                            Act::Change(match m.kind {
                                MemberKind::Fn => format!("calls `{}`", m.name),
                                MemberKind::Let => format!("asks `{}`", m.name),
                                MemberKind::Set => format!("sets `{}`", m.name),
                            })
                        })
                    }
                    // On another entity: the mod's own function is what its body
                    // does; another mod's, what its surface says, when the engine
                    // runs its callee in `read` mode [creatures-1 item 9, E3].
                    ExprKind::RemoteCall {
                        component, func, ..
                    } => {
                        let c = &components[*component as usize];
                        let f = &c.fns[*func];
                        name = Some(f.name.clone());
                        match &c.foreign {
                            None => Some(Act::Call(*component as usize, *func)),
                            // Reading another mod's `pub var` or `pub let`: the
                            // function its mod makes for it reads and changes
                            // nothing [K2b, X4].
                            Some(_) if remote.in_read && f.getter.is_some() => None,
                            Some(module)
                                if remote.in_read
                                    && remote.deps.iter().any(|d| {
                                        &d.module == module
                                            && d.component == c.name
                                            && d.name == f.name
                                            && d.computes_only
                                    }) =>
                            {
                                None
                            }
                            Some(module) => Some(Act::Change(format!(
                                "calls `{}.{}` on another entity, which `{module}` doesn't say computes only",
                                c.name, f.name
                            ))),
                        }
                    }
                    // On a data record's struct (`task.kind.counts(…)`): the struct's
                    // own function, which computes only unless the trait says it
                    // acts [rung 13, questions 1 and 2].
                    ExprKind::TraitCall {
                        thing,
                        trait_id,
                        method,
                        name: f,
                        ..
                    } if matches!(thing.ty, crate::ty::Ty::Trait(_)) => prelude
                        .traits
                        .get(*trait_id as usize)
                        .and_then(|t| t.fns.get(*method))
                        .filter(|tf| tf.acts)
                        .map(|_| Act::Change(format!("calls `{f}`, which acts"))),
                    // On a thing that offers the trait (an entity's component or a
                    // block, any mod's): what the trait promises of the function,
                    // when the engine runs its callee in `read` mode. A function
                    // the trait doesn't mark `acts` computes only, and every
                    // offerer's is held to that where it is written (P0426) [H3,
                    // C16].
                    ExprKind::TraitCall {
                        trait_id,
                        method,
                        name: f,
                        ..
                    } => {
                        let acts = prelude
                            .traits
                            .get(*trait_id as usize)
                            .and_then(|t| t.fns.get(*method))
                            .is_none_or(|tf| tf.acts);
                        if acts {
                            Some(Act::Change(format!(
                                "calls `{f}` through a trait, which acts"
                            )))
                        } else if !remote.in_read {
                            Some(Act::Change(format!(
                                "calls `{f}` through a trait, on what this engine doesn't call in `read` mode"
                            )))
                        } else {
                            None
                        }
                    }
                    ExprKind::Mint { .. } => Some(Act::Change("makes an amount".into())),
                    ExprKind::AddComponent { component, .. } => Some(Act::Change(format!(
                        "adds `{}`",
                        components[*component as usize].name
                    ))),
                    ExprKind::AmountVar { op, .. } | ExprKind::AmountHeld { op, .. }
                        if *op != AmountOp::Value =>
                    {
                        Some(Act::Change("moves an amount".into()))
                    }
                    ExprKind::Random { .. } => Some(Act::Random),
                    ExprKind::Wait(w) => Some(match &w.kind {
                        WaitKind::Event(_) | WaitKind::Fill(_) => Act::WaitEvent,
                        WaitKind::First(arms)
                            if arms.iter().any(|a| matches!(a.trigger, Trigger::Event(_))) =>
                        {
                            Act::WaitEvent
                        }
                        kind => Act::Wait {
                            until: match kind {
                                WaitKind::Until(_) => true,
                                WaitKind::First(arms) => {
                                    arms.iter().any(|a| matches!(a.trigger, Trigger::Until(_)))
                                }
                                _ => false,
                            },
                        },
                    }),
                    ExprKind::Start { .. } => Some(Act::Start),
                    ExprKind::Call {
                        component, func, ..
                    } => {
                        let c = &components[*component as usize];
                        name = c.fns.get(*func).map(|f| f.name.clone());
                        Some(Act::Call(*component as usize, *func))
                    }
                    _ => None,
                };
                if let Some(act) = act {
                    out.push(Event {
                        act,
                        at: e.range,
                        name,
                        whole: whole.filter(|(r, _)| *r == e.range).map(|(_, s)| s),
                    });
                }
            }
        }
        true
    });
    out.sort_by_key(|e| (e.at.start, e.at.end));
    out
}

/// Which bodies do something `rule` refuses, themselves or through the calls they
/// make, closed over calls that come back round.
fn closure(evs: &[Vec<Event>], index: &BTreeMap<(usize, usize), usize>, rule: Rule) -> Vec<bool> {
    let mut bad: Vec<bool> = evs
        .iter()
        .map(|e| e.iter().any(|x| rule.refuses(&x.act)))
        .collect();
    loop {
        let mut changed = false;
        for i in 0..evs.len() {
            if bad[i] {
                continue;
            }
            let through = evs[i].iter().any(|x| match x.act {
                Act::Call(c, f) => index.get(&(c, f)).is_some_and(|&j| bad[j]),
                _ => false,
            });
            if through {
                bad[i] = true;
                changed = true;
            }
        }
        if !changed {
            return bad;
        }
    }
}

/// The first thing body `i` does that `rule` refuses: itself, or a call of a
/// function that does.
fn first<'e>(
    evs: &'e [Vec<Event>],
    index: &BTreeMap<(usize, usize), usize>,
    bad: &[bool],
    rule: Rule,
    i: usize,
) -> Option<&'e Event> {
    evs[i].iter().find(|x| match x.act {
        Act::Call(c, f) => index.get(&(c, f)).is_some_and(|&j| bad[j]),
        _ => rule.refuses(&x.act),
    })
}

/// A hook's place, as its messages name it.
struct Hooked<'h> {
    shape: SlotShape,
    file: &'h str,
    /// The brain's name: `magpie` for `game:magpie`.
    brain: Option<String>,
    candidate: Candidate,
}

/// The help that says why a hook computes only [H3].
fn why_computes(h: &Hooked<'_>) -> String {
    let brain = h
        .brain
        .as_deref()
        .map_or("a brain".to_string(), |b| format!("the {b}"));
    let runs = match (h.shape, h.candidate) {
        (SlotShape::Score, Candidate::Drop) => format!("It runs for every drop {brain} sees"),
        (SlotShape::Score, Candidate::Entity) => {
            format!("It runs for every entity {brain} considers")
        }
        (SlotShape::Score, Candidate::None) => format!("It runs whenever {brain} chooses"),
        (SlotShape::Condition, _) => format!("It runs whenever {brain} checks it"),
        _ => format!("It runs whenever {brain} looks for its target"),
    };
    format!(
        "{runs}, often several times a second, and its answer must not depend on how often. Do this in a task instead."
    )
}

/// What `random` is refused for [H3, open question 12].
fn why_random(h: &Hooked<'_>) -> String {
    let brain = h
        .brain
        .as_deref()
        .map_or("a brain".to_string(), |b| format!("the {b}"));
    format!(
        "`random` answers differently each time it is asked, so what {brain} chooses would depend on when it asks. Do this in a task instead."
    )
}

/// The brain's name, as a sentence says it: `game:grey_wolf` is "grey wolf".
fn brain_name(key: &str) -> String {
    key.rsplit(':').next().unwrap_or(key).replace('_', " ")
}

/// The stretch of `text` a fix takes away to remove statement `stmt`: the
/// statement, a `;` after it and the spaces after that, or its whole line when it
/// stands alone on one.
fn removal(text: &str, stmt: TextRange) -> TextRange {
    let (start, mut end) = (stmt.start as usize, stmt.end as usize);
    if end > text.len() || start > end {
        return stmt;
    }
    let rest = &text[end..];
    let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    if rest[spaces..].starts_with(';') {
        end += spaces + 1;
        let after = &text[end..];
        end += after.len() - after.trim_start_matches([' ', '\t']).len();
    }
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
    let before = text[line_start..start].trim();
    let after = text[end..line_end].trim();
    if before.is_empty() && (after.is_empty() || after.starts_with("//")) {
        let to = (line_end + 1).min(text.len());
        return TextRange::new(line_start as u32, to as u32);
    }
    TextRange::new(start as u32, end as u32)
}

/// A name within a call: `drop_here` in `beak.drop_here()`.
fn name_in(text: Option<&String>, at: TextRange, name: &str) -> TextRange {
    let Some(call) = text.and_then(|t| t.get(at.start as usize..at.end as usize)) else {
        return at;
    };
    let found = call
        .match_indices(name)
        .filter(|(i, _)| {
            let before = call[..*i].chars().last();
            let after = call[i + name.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .map(|(i, _)| i)
        .next();
    match found {
        Some(i) => TextRange::new(at.start + i as u32, at.start + (i + name.len()) as u32),
        None => at,
    }
}

/// Check the mod's hooks: each score, condition and target computes only, and
/// each task neither waits until something is true nor starts a task (module
/// docs). `texts` are the mod's files, by path, for where a message points and
/// what a fix removes.
/// What a struct's function that changes something is told [H3; rung 13, question
/// 1]: its trait's `///` lines say why it computes only (the first sentence the
/// reason, the rest the help), when the function offers one that has them.
pub fn struct_change(
    prelude: &HostPrelude,
    holder: crate::items::Holder,
    fname: &str,
    at: TextRange,
) -> Diagnostic {
    let doc = match holder {
        crate::items::Holder::Struct(ty) => {
            prelude.structs.iter().find(|s| s.ty == ty).and_then(|s| {
                s.traits.iter().find_map(|t| {
                    prelude.traits[*t as usize]
                        .fns
                        .iter()
                        .find(|f| f.name == fname)
                        .and_then(|f| f.doc.clone())
                })
            })
        }
        _ => None,
    };
    let (reason, help) = match doc {
        Some(d) => {
            let (first, rest) = match d.find(". ") {
                Some(i) => (d[..=i].to_string(), d[i + 2..].trim().to_string()),
                None => (d.clone(), String::new()),
            };
            let mut chars = first.chars();
            let reason = match chars.next() {
                Some(c) => c.to_lowercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            };
            (reason, rest)
        }
        None => (
            "a struct's function changes nothing.".to_string(),
            "Do this in a component, whose state it is.".to_string(),
        ),
    };
    let d = Diagnostic::error(
        "P0491",
        at,
        format!("`{fname}` only works things out: {reason}"),
    );
    if help.is_empty() { d } else { d.help(help) }
}

/// The trait a component's or block type's function `fname` offers a function of
/// that the trait doesn't mark `acts` (one that computes only) [trait-remainders].
fn quiet_trait_fn(prelude: &HostPrelude, c: &ComponentSig, fname: &str) -> Option<u16> {
    c.offers.iter().map(|(t, _)| *t).find(|t| {
        prelude
            .traits
            .get(*t as usize)
            .is_some_and(|tr| tr.fns.iter().any(|tf| tf.name == fname && !tf.acts))
    })
}

/// What a component's or block type's function that offers a trait's function that
/// computes only, and changes something, is told: the trait's `///` words when it
/// has them, as [`struct_change`]'s [H3, C16; trait-remainders].
fn offered_change(
    prelude: &HostPrelude,
    c: &ComponentSig,
    fname: &str,
    at: TextRange,
) -> Diagnostic {
    let Some(t) = quiet_trait_fn(prelude, c, fname) else {
        return struct_change(prelude, c.holder, fname, at);
    };
    let tr = &prelude.traits[t as usize];
    let doc = tr
        .fns
        .iter()
        .find(|f| f.name == fname)
        .and_then(|f| f.doc.clone());
    let reason = match doc {
        Some(d) => {
            let first = d.find(". ").map_or(d.clone(), |i| d[..=i].to_string());
            let mut chars = first.chars();
            match chars.next() {
                Some(c) => c.to_lowercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
        None => format!(
            "`{}`'s `{fname}` isn't marked `acts`, so it changes nothing.",
            tr.name
        ),
    };
    Diagnostic::error(
        "P0491",
        at,
        format!("`{fname}` only works things out: {reason}"),
    )
    .help(format!(
        "A trait's function that may change the world is marked `acts`, in the trait and in each type that offers it (`fn {fname}(…) acts`): a score may call one that isn't."
    ))
}

pub fn check(
    components: &[ComponentSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
    texts: &BTreeMap<String, String>,
    remote: Remote<'_>,
) -> Found {
    let evs: Vec<Vec<Event>> = bodies
        .iter()
        .map(|b| events(b, components, prelude, remote))
        .collect();
    let index: BTreeMap<(usize, usize), usize> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| ((b.component, b.func), i))
        .collect();
    let changes = closure(&evs, &index, Rule::Computes);
    let task_bad = closure(&evs, &index, Rule::Task);
    let struct_bad = closure(&evs, &index, Rule::Struct);
    let mut found = Found {
        computes_only: bodies
            .iter()
            .zip(&changes)
            .filter(|(_, bad)| !**bad)
            .map(|(b, _)| (b.component, b.func))
            .collect(),
        ..Found::default()
    };
    let line_of = |file: &str, r: TextRange| -> u32 {
        texts
            .get(file)
            .map_or(0, |t| LineIndex::new(t).line_col(r.start).line)
    };
    // What a function does that `rule` refuses, followed through the calls that
    // lead to it: "calls `tidy`, which changes `seen`", with where it is.
    let chain = |rule: Rule, bad: &[bool], from: usize| -> (String, String, u32) {
        let mut i = from;
        let mut said = String::new();
        let mut seen = BTreeSet::new();
        while seen.insert(i) {
            let Some(e) = first(&evs, &index, bad, rule, i) else {
                break;
            };
            match e.act {
                Act::Call(c, f) => {
                    let Some(&j) = index.get(&(c, f)) else { break };
                    said.push_str(&format!("calls `{}`, which ", components[c].fns[f].name));
                    i = j;
                }
                _ => {
                    said.push_str(&e.act.clause());
                    let file = bodies[i].file;
                    return (said, file_name(file).to_string(), line_of(file, e.at));
                }
            }
        }
        (said, String::new(), 0)
    };
    let mut told: BTreeSet<(usize, usize, Rule)> = BTreeSet::new();
    for (ci, c) in components.iter().enumerate() {
        for hook in &c.hooks {
            let HookMember::Fn(fi) = hook.member else {
                continue;
            };
            let rule = match hook.shape {
                SlotShape::Score | SlotShape::Condition | SlotShape::Target => Rule::Computes,
                SlotShape::Task => Rule::Task,
                SlotShape::Event => continue,
            };
            let Some(&j) = index.get(&(ci, fi)) else {
                continue;
            };
            let bad = match rule {
                Rule::Computes | Rule::Struct => &changes,
                Rule::Task => &task_bad,
            };
            if !bad[j] || !told.insert((ci, fi, rule)) {
                continue;
            }
            let Some(e) = first(&evs, &index, bad, rule, j) else {
                continue;
            };
            let b = &bodies[j];
            let text = texts.get(b.file);
            let fname = &c.fns[fi].name;
            let h = Hooked {
                shape: hook.shape,
                file: hook.file_name(),
                brain: hook.brain.as_deref().map(brain_name),
                candidate: hook.candidate,
            };
            let at = match &e.name {
                Some(n) => name_in(text, e.at, n),
                None => e.at,
            };
            // Through a call: what the function it calls does, and where.
            let through = match e.act {
                Act::Call(cc, cf) => index.get(&(cc, cf)).map(|&k| {
                    let (what, file, line) = chain(rule, bad, k);
                    format!(
                        "`{}` {what} ({file} line {line}). ",
                        components[cc].fns[cf].name
                    )
                }),
                _ => None,
            };
            let through = through.unwrap_or_default();
            let d = match rule {
                Rule::Computes | Rule::Struct => {
                    let why = if e.act == Act::Random {
                        why_random(&h)
                    } else {
                        why_computes(&h)
                    };
                    let d = Diagnostic::error(
                        "P0491",
                        at,
                        format!(
                            "`{fname}` is {} ({}), so it can only work things out, not change anything.",
                            h.shape.a(),
                            h.file
                        ),
                    )
                    .help(format!("{through}{why}"));
                    match (e.whole, text) {
                        (Some(stmt), Some(t)) => d.fix("Remove the change", removal(t, stmt), ""),
                        _ => d,
                    }
                }
                Rule::Task => {
                    let start = e.act == Act::Start
                        || matches!(e.act, Act::Call(cc, cf)
                        if index.get(&(cc, cf)).is_some_and(|&k| {
                            let (what, _, _) = chain(rule, bad, k);
                            what.ends_with("starts a task")
                        }));
                    if start {
                        Diagnostic::error(
                            "P0492",
                            at,
                            format!(
                                "`{fname}` is a task ({}), and a task belongs to the brain: it can't start one of its own",
                                h.file
                            ),
                        )
                        .help(format!(
                            "{through}Call the function instead: the task waits for it, and the brain stops both together."
                        ))
                    } else {
                        Diagnostic::error(
                            "P0492",
                            at,
                            format!(
                                "`{fname}` is a task ({}), and a task can't `wait until` in this compiler",
                                h.file
                            ),
                        )
                        .help(format!(
                            "{through}A waiting task wakes only when its wait is over. Wait a while and look again: `while !ready {{ wait 0.25s }}`."
                        ))
                    }
                }
            };
            found.diagnostics.push(d.in_file(b.file));
        }
    }
    // A struct's functions compute only, unless one acts [H3; rung 13, questions 1
    // and 2]: they may read anything, and change nothing.
    for (ci, c) in components.iter().enumerate() {
        // A component's or a block type's function that offers a trait's function
        // the trait doesn't mark `acts` computes only as well: what a score may call
        // through the trait counts on it [H3, C16; trait-remainders].
        let is_struct = matches!(
            c.holder,
            crate::items::Holder::Struct(_) | crate::items::Holder::Free
        );
        for (fi, f) in c.fns.iter().enumerate() {
            if f.acts || f.default_of.is_some() {
                continue;
            }
            if !is_struct && quiet_trait_fn(prelude, c, &f.name).is_none() {
                continue;
            }
            let Some(&j) = index.get(&(ci, fi)) else {
                continue;
            };
            if !struct_bad[j] || !told.insert((ci, fi, Rule::Struct)) {
                continue;
            }
            let Some(e) = first(&evs, &index, &struct_bad, Rule::Struct, j) else {
                continue;
            };
            let b = &bodies[j];
            let text = texts.get(b.file);
            let at = match &e.name {
                Some(n) => name_in(text, e.at, n),
                None => e.at,
            };
            let through = match e.act {
                Act::Call(cc, cf) => index.get(&(cc, cf)).map(|&k| {
                    let (what, file, line) = chain(Rule::Struct, &struct_bad, k);
                    format!(
                        "`{}` {what} ({file} line {line}). ",
                        components[cc].fns[cf].name
                    )
                }),
                _ => None,
            }
            .unwrap_or_default();
            let mut d = if is_struct {
                struct_change(prelude, c.holder, &f.name, at)
            } else {
                offered_change(prelude, c, &f.name, at)
            };
            let help = format!("{through}{}", d.help.clone().unwrap_or_default());
            d.help = (!help.is_empty()).then_some(help);
            let d = match (e.whole, text) {
                (Some(stmt), Some(t)) => d.fix("Remove the change", removal(t, stmt), ""),
                _ => d,
            };
            found.diagnostics.push(d.in_file(b.file));
        }
    }
    found
}
