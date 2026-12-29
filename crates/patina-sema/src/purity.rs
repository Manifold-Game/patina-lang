//! What a function's code does, closed over the functions of the mod it calls, and
//! the core's rule on it: a function that only works things out changes nothing
//! [H3].
//!
//! Each body's [`Event`]s are what it does that a rule may refuse, in source order:
//! a change (a var written, `emit`, a unique value taken, given or made, a call of a
//! host member the host doesn't admit in `read` mode), `random`, a wait, `start`,
//! `fail`, and a call of the mod's own function, which is what that function does. A
//! call on another entity is what its function does: the mod's own function by its
//! body, another mod's by its surface's word, when the engine runs a call's callee
//! in `read` mode (`call_on` in `read`, engine E3); without that, every call on
//! another entity is a change [creatures-1 item 9].
//!
//! [`Purity::of`] works the events out for every function and closes them over the
//! calls between them ([`crate::summary`]): which functions **compute only**, and,
//! for any rule ([`Purity::closure`]), which do something it refuses and the first
//! place they do it ([`Purity::first`], [`Purity::chain`]). The core holds a
//! struct's functions, and a function offering a trait's function the trait doesn't
//! mark `acts`, to computing only ([`check_structs`]); a host's checker rules hold
//! its own places to the same summaries (Manifold's brain hooks, which compute only
//! or wait only for a time [H3, H4]).
//!
//! Each function's verdict (it computes only, or not) is kept: a dependent mod sees
//! a function's signature and the verdict on its surface, not its body.

use std::collections::{BTreeMap, BTreeSet};

use patina_syntax::{LineIndex, TextRange};

use crate::diag::{Diagnostic, file_name};
use crate::items::UnitSig;
use crate::prelude::{HostPrelude, MemberKind};
use crate::thir::{ConservedUse, ExprKind, Node, Place, Stmt, Trigger, TypedBody, WaitKind, walk};

/// What a call on another entity is to a score [H3; creatures-1 item 9]: the
/// dependencies' functions, with whether each computes only, and whether the
/// engine runs another mod's callee in `read` mode (`call_on` admitted in `read`,
/// engine E3).
#[derive(Clone, Copy, Debug, Default)]
pub struct Remote<'a> {
    pub deps: &'a [crate::interface::DepFn],
    pub in_read: bool,
}

/// One function's body: `unit`'s function `func`.
pub struct BodyIn<'a> {
    pub unit: usize,
    pub func: usize,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// Something a body does that a rule about what code may do refuses or allows: a
/// change, a wait, a call of the mod's own function (followed through its summary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// A change [H3], said as a clause: "changes `seen`".
    Change(String),
    /// `emit`, a change too, said as a clause: "emits `opened`".
    Emit(String),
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
    /// A call of the mod's function: unit, function.
    Call(usize, usize),
}

/// One thing a body does, where it does it.
#[derive(Clone, Debug)]
pub struct Event {
    /// What it does.
    pub act: Act,
    /// Where: the statement or the expression.
    pub at: TextRange,
    /// The name within `at` a message points at: a host member's or a function's.
    pub name: Option<String>,
    /// The statement this is the whole of, which a fix removes.
    pub whole: Option<TextRange>,
}

impl Act {
    /// How a message says it, for one found through a call: "changes `seen`".
    pub fn clause(&self) -> String {
        match self {
            Act::Change(what) | Act::Emit(what) => what.clone(),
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
    units: &[UnitSig],
    prelude: &HostPrelude,
    remote: Remote<'_>,
) -> Vec<Event> {
    let comp = &units[b.unit];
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
                    // A place of the host's own: "changes its block".
                    Stmt::Assign {
                        place: Place::Host(p),
                        range,
                        ..
                    } => Some((
                        Act::Change(format!("changes its {}", p.write.reads.unwrap_or("host"))),
                        *range,
                        *range,
                    )),
                    Stmt::MapSet { var, range, .. } => Some((
                        Act::Change(format!("changes `{}`", comp.vars[*var].name)),
                        *range,
                        *range,
                    )),
                    Stmt::Emit { name, range, .. } => {
                        Some((Act::Emit(format!("emits `{name}`")), *range, *range))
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
                    ExprKind::RemoteCall { unit, func, .. } => {
                        let c = &units[*unit as usize];
                        let f = &c.fns[*func];
                        name = Some(f.name.clone());
                        match &c.foreign {
                            None => Some(Act::Call(*unit as usize, *func)),
                            // Reading another mod's `pub var` or `pub let`: the
                            // function its mod makes for it reads and changes
                            // nothing [K2b, X4].
                            Some(_) if remote.in_read && f.getter.is_some() => None,
                            Some(module)
                                if remote.in_read
                                    && remote.deps.iter().any(|d| {
                                        &d.module == module
                                            && d.unit == c.name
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
                    // On a thing that offers the trait (an entity's unit or a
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
                                "calls `{f}` through a trait, on what this {} doesn't call in `read` mode",
                                prelude.words().noun("host")
                            )))
                        } else {
                            None
                        }
                    }
                    ExprKind::Mint { .. } => Some(Act::Change("makes an amount".into())),
                    ExprKind::AddUnit { unit, .. } => Some(Act::Change(format!(
                        "adds `{}`",
                        units[*unit as usize].name
                    ))),
                    ExprKind::ConservedVar { op, .. } | ExprKind::ConservedHeld { op, .. }
                        if *op != ConservedUse::Value =>
                    {
                        Some(Act::Change("moves an amount".into()))
                    }
                    ExprKind::Random { .. } | ExprKind::RandomIn(_) => Some(Act::Random),
                    ExprKind::Wait(w) => Some(match &w.kind {
                        WaitKind::Event(_) | WaitKind::Job(_) => Act::WaitEvent,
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
                    ExprKind::Call { unit, func, .. } => {
                        let c = &units[*unit as usize];
                        name = c.fns.get(*func).map(|f| f.name.clone());
                        Some(Act::Call(*unit as usize, *func))
                    }
                    // A list, a map or an amount changed in its var: `xs.add(1)`,
                    // `m.remove(k)`.
                    _ => match crate::thir::changes(&n) {
                        Some(Place::Var(i)) => {
                            Some(Act::Change(format!("changes `{}`", comp.vars[i].name)))
                        }
                        _ => None,
                    },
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

/// What "computes only" refuses: anything a body does itself. A call is what its
/// callee does.
pub fn changes(act: &Act) -> bool {
    !matches!(act, Act::Call(..))
}

/// What a struct's function may not do: change anything, ask `random` or start a
/// task. It may read anything, fail and wait [rung 13, question 1].
fn struct_refuses(act: &Act) -> bool {
    matches!(
        act,
        Act::Change(_) | Act::Emit(_) | Act::Random | Act::Start
    )
}

/// What a call onto another carrier's unit may not do on a host that runs it
/// inside the caller's run ([`crate::limits::Lack::CarrierCallEffects`]): start a
/// task, or `emit`.
fn carrier_refuses(act: &Act) -> bool {
    matches!(act, Act::Start | Act::Emit(_))
}

/// A host that runs a call onto another carrier's unit inside the caller's run
/// ([`crate::limits::Lack::CarrierCallEffects`]) refuses one whose function, or what
/// it calls, starts a task or emits: the task would be the caller's, and what it
/// raised heard on the caller's carrier. P0984 at the function's name, saying what
/// does it and where. A call of a function that waits is refused for that instead
/// ([`crate::limits::Lack::CarrierCallWaits`]).
pub fn check_carrier_calls(
    purity: &Purity<'_>,
    units: &[UnitSig],
    prelude: &HostPrelude,
    texts: &BTreeMap<String, String>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if !prelude
        .limits
        .lacks(crate::limits::Lack::CarrierCallEffects)
    {
        return out;
    }
    let bad = purity.closure(carrier_refuses);
    let carrier = prelude.words().noun("carrier");
    for b in purity.bodies() {
        walk(&b.body.stmts, &mut |n| {
            if let Node::Expr(e) = n
                && let ExprKind::RemoteCall {
                    unit,
                    func,
                    waits: None,
                    ..
                } = &e.kind
                && units[*unit as usize].foreign.is_none()
                && let Some(j) = purity.body(*unit as usize, *func)
                && bad[j]
            {
                let name = &units[*unit as usize].fns[*func].name;
                let (what, file, line) = purity.chain(units, texts, &carrier_refuses, &bad, j);
                let at = name_in(texts.get(b.file), e.range, name);
                out.push(
                    crate::limits::carrier_effect_refusal(at, name, &what, (&file, line), carrier)
                        .in_file(b.file),
                );
            }
            true
        });
    }
    out
}

/// Every function's events, and which of them compute only, closed over the calls
/// between them.
pub struct Purity<'b> {
    bodies: &'b [BodyIn<'b>],
    events: Vec<Vec<Event>>,
    index: BTreeMap<(usize, usize), usize>,
    changes: Vec<bool>,
}

impl<'b> Purity<'b> {
    /// Work out what each of `bodies` does, and close it over their calls.
    pub fn of(
        units: &[UnitSig],
        prelude: &HostPrelude,
        bodies: &'b [BodyIn<'b>],
        remote: Remote<'_>,
    ) -> Self {
        let events: Vec<Vec<Event>> = bodies
            .iter()
            .map(|b| events(b, units, prelude, remote))
            .collect();
        let index: BTreeMap<(usize, usize), usize> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| ((b.unit, b.func), i))
            .collect();
        let mut p = Purity {
            bodies,
            events,
            index,
            changes: Vec::new(),
        };
        p.changes = p.closure(changes);
        p
    }

    /// The bodies, in the order given.
    pub fn bodies(&self) -> &'b [BodyIn<'b>] {
        self.bodies
    }

    /// Function `func` of `unit`'s place among the bodies.
    pub fn body(&self, unit: usize, func: usize) -> Option<usize> {
        self.index.get(&(unit, func)).copied()
    }

    /// What body `i` does itself, in source order.
    pub fn events(&self, i: usize) -> &[Event] {
        &self.events[i]
    }

    /// Which bodies change something, themselves or through what they call: the
    /// closure of [`changes`].
    pub fn changing(&self) -> &[bool] {
        &self.changes
    }

    /// The functions that compute only, themselves and through what they call:
    /// `(component, function)`.
    pub fn computes_only(&self) -> BTreeSet<(usize, usize)> {
        self.bodies
            .iter()
            .zip(&self.changes)
            .filter(|(_, bad)| !**bad)
            .map(|(b, _)| (b.unit, b.func))
            .collect()
    }

    /// Which bodies do something `refuses` refuses, themselves or through the calls
    /// they make, closed over calls that come back round.
    pub fn closure(&self, refuses: impl Fn(&Act) -> bool) -> Vec<bool> {
        let own: Vec<bool> = self
            .events
            .iter()
            .map(|e| e.iter().any(|x| refuses(&x.act)))
            .collect();
        let calls: Vec<Vec<crate::summary::Call<()>>> = self
            .events
            .iter()
            .map(|e| {
                e.iter()
                    .filter_map(|x| match x.act {
                        Act::Call(c, f) => self.body(c, f).map(crate::summary::Call::to),
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        crate::summary::summarize(own, &calls)
    }

    /// The first thing body `i` does that `refuses` refuses: itself, or a call of a
    /// function that does (`bad`, its [`Purity::closure`]).
    pub fn first(&self, bad: &[bool], refuses: &dyn Fn(&Act) -> bool, i: usize) -> Option<&Event> {
        self.events[i].iter().find(|x| match x.act {
            Act::Call(c, f) => self.body(c, f).is_some_and(|j| bad[j]),
            _ => refuses(&x.act),
        })
    }

    /// What body `from` does that `refuses` refuses, followed through the calls
    /// that lead to it: "calls `tidy`, which changes `seen`", with the file and line
    /// where it is. `texts` are the mod's files, by path.
    pub fn chain(
        &self,
        units: &[UnitSig],
        texts: &BTreeMap<String, String>,
        refuses: &dyn Fn(&Act) -> bool,
        bad: &[bool],
        from: usize,
    ) -> (String, String, u32) {
        let line_of = |file: &str, r: TextRange| -> u32 {
            texts
                .get(file)
                .map_or(0, |t| LineIndex::new(t).line_col(r.start).line)
        };
        let mut i = from;
        let mut said = String::new();
        let mut seen = BTreeSet::new();
        while seen.insert(i) {
            let Some(e) = self.first(bad, refuses, i) else {
                break;
            };
            match e.act {
                Act::Call(c, f) => {
                    let Some(j) = self.body(c, f) else { break };
                    said.push_str(&format!("calls `{}`, which ", units[c].fns[f].name));
                    i = j;
                }
                _ => {
                    said.push_str(&e.act.clause());
                    let file = self.bodies[i].file;
                    return (said, file_name(file).to_string(), line_of(file, e.at));
                }
            }
        }
        (said, String::new(), 0)
    }

    /// What event `e` reaches through the call it is, as a help's first sentence
    /// says it: "`tidy` changes `seen` (a.pta line 4). " Empty for an event that is
    /// no call.
    pub fn through(
        &self,
        units: &[UnitSig],
        texts: &BTreeMap<String, String>,
        refuses: &dyn Fn(&Act) -> bool,
        bad: &[bool],
        e: &Event,
    ) -> String {
        match e.act {
            Act::Call(cc, cf) => self.body(cc, cf).map(|k| {
                let (what, file, line) = self.chain(units, texts, refuses, bad, k);
                format!("`{}` {what} ({file} line {line}). ", units[cc].fns[cf].name)
            }),
            _ => None,
        }
        .unwrap_or_default()
    }
}

/// The core's rule [H3; rung 13, questions 1 and 2]: a struct's functions compute
/// only, unless one acts; they may read anything, and change nothing. So does a
/// unit's or a block type's function that offers a trait's function the trait
/// doesn't mark `acts`: what a caller through the trait counts on [H3, C16;
/// trait-remainders]. Each is P0491 at the first change, with a fix that removes it
/// when it is a statement of its own.
pub fn check_structs(
    purity: &Purity<'_>,
    units: &[UnitSig],
    prelude: &HostPrelude,
    texts: &BTreeMap<String, String>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let struct_bad = purity.closure(struct_refuses);
    let mut told: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (ci, c) in units.iter().enumerate() {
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
            let Some(j) = purity.body(ci, fi) else {
                continue;
            };
            if !struct_bad[j] || !told.insert((ci, fi)) {
                continue;
            }
            let Some(e) = purity.first(&struct_bad, &struct_refuses, j) else {
                continue;
            };
            let b = &purity.bodies()[j];
            let text = texts.get(b.file);
            let at = match &e.name {
                Some(n) => name_in(text, e.at, n),
                None => e.at,
            };
            let through = purity.through(units, texts, &struct_refuses, &struct_bad, e);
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
            out.push(d.in_file(b.file));
        }
    }
    out
}

/// The stretch of `text` a fix takes away to remove statement `stmt`: the
/// statement, a `;` after it and the spaces after that, or its whole line when it
/// stands alone on one.
pub fn removal(text: &str, stmt: TextRange) -> TextRange {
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
pub fn name_in(text: Option<&String>, at: TextRange, name: &str) -> TextRange {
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
            "Do this in a function of what holds the state.".to_string(),
        ),
    };
    let d = Diagnostic::error(
        "P0491",
        at,
        format!("`{fname}` only works things out: {reason}"),
    );
    if help.is_empty() { d } else { d.help(help) }
}

/// The trait a unit's or block type's function `fname` offers a function of
/// that the trait doesn't mark `acts` (one that computes only) [trait-remainders].
fn quiet_trait_fn(prelude: &HostPrelude, c: &UnitSig, fname: &str) -> Option<u16> {
    c.offers.iter().map(|(t, _)| *t).find(|t| {
        prelude
            .traits
            .get(*t as usize)
            .is_some_and(|tr| tr.fns.iter().any(|tf| tf.name == fname && !tf.acts))
    })
}

/// What a unit's or block type's function that offers a trait's function that
/// computes only, and changes something, is told: the trait's `///` words when it
/// has them, as [`struct_change`]'s [H3, C16; trait-remainders].
fn offered_change(prelude: &HostPrelude, c: &UnitSig, fname: &str, at: TextRange) -> Diagnostic {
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
