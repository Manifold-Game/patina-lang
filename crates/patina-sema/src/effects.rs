//! What each of a mod's functions reads and changes, for its published interface
//! [X6; Q40, the owner's decision, 2026-12-05].
//!
//! A release's interface (`.patina/interface.pta`) says of each `pub fn` what it
//! reads and what it changes, in marks on a line of their own just above it
//! ([`crate::interface::marks`]):
//!
//! ```text
//!     @reads(count, Entity.position) @changes(count, World.spawn)
//!     pub fn reset(to: int)
//! ```
//!
//! The compiler works it out from the function's body and everything of its own mod
//! it calls or starts, as [`crate::purity`] works out what computes only. Each side is
//! a list, sorted, and empty brackets when it is empty:
//!
//! - a var or a setting of the function's own component, by its name (`count`); of
//!   another of the mod's components, by the component and its name
//!   (`Gauge.level`); a block's properties, `block`;
//! - a host member, by its type and name (`Entity.position`, `World.spawn`): a member
//!   the host admits in `read` mode reads, any other changes, as for a score [H3];
//! - an event it emits, `event opened`; a component it adds, `adds Frozen`; an amount
//!   it makes, `Coins.mint`; `random`, which it reads;
//! - another mod's function it calls, by that mod (`belts.Belt.push`): it reads when
//!   that mod's surface says it computes only (or it reads a `pub var`), and changes
//!   otherwise; a trait's function, by the trait (`Freezable.freeze`), changes when
//!   the trait says it acts.
//!
//! A dependent never reads the line, and the grade a release takes ignores it, so a
//! function that comes to read or change something else grades internal, unless that
//! costs it its `@computes_only`, which breaks [H3, X6].

use std::collections::{BTreeMap, BTreeSet};

use crate::interface::marks;
use crate::items::UnitSig;
use crate::prelude::{HostPrelude, MemberKind};
use crate::purity::{BodyIn, Remote};
use crate::thir::{ConservedUse, ExprKind, MapOp, Node, Place, Stmt, walk};

/// One thing a function reads or changes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thing {
    /// A var or a setting of the mod's component `.0`, by its name.
    Member(usize, String),
    /// Anything else, as the line says it.
    Named(String),
}

/// What one function reads and changes, itself and through the mod's functions it
/// calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Found {
    reads: BTreeSet<Thing>,
    changes: BTreeSet<Thing>,
    /// The mod's own functions it calls or starts: component, function.
    calls: BTreeSet<(usize, usize)>,
}

/// What function `func` of component `component` reads and changes, as its line
/// says it (`@reads(…) @changes(…)`), for each of `bodies`, keyed by component and
/// function name.
pub fn lines(
    components: &[UnitSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
    remote: Remote<'_>,
) -> BTreeMap<(String, String), String> {
    let found: BTreeMap<(usize, usize), Found> = bodies
        .iter()
        .map(|b| {
            (
                (b.component, b.func),
                of_body(b, components, prelude, remote),
            )
        })
        .collect();
    let mut out = BTreeMap::new();
    for &(ci, fi) in found.keys() {
        // Closed over the calls, those that come back round once.
        let (mut reads, mut changes) = (BTreeSet::new(), BTreeSet::new());
        let mut seen = BTreeSet::new();
        let mut next = vec![(ci, fi)];
        while let Some(at) = next.pop() {
            if !seen.insert(at) {
                continue;
            }
            let Some(f) = found.get(&at) else { continue };
            reads.extend(f.reads.iter().cloned());
            changes.extend(f.changes.iter().cloned());
            next.extend(f.calls.iter().copied());
        }
        let said = |things: &BTreeSet<Thing>| -> String {
            let names: BTreeSet<String> = things
                .iter()
                .map(|t| match t {
                    Thing::Member(c, name) if *c == ci => name.clone(),
                    Thing::Member(c, name) => format!("{}.{name}", components[*c].name),
                    Thing::Named(n) => n.clone(),
                })
                .collect();
            names.into_iter().collect::<Vec<_>>().join(", ")
        };
        let Some(c) = components.get(ci) else {
            continue;
        };
        let Some(f) = c.fns.get(fi) else { continue };
        out.insert(
            (c.name.clone(), f.name.clone()),
            format!(
                "@{}({}) @{}({})",
                marks::READS,
                said(&reads),
                marks::CHANGES,
                said(&changes)
            ),
        );
    }
    out
}

/// What body `b` reads and changes itself, and the mod's functions it calls.
fn of_body(
    b: &BodyIn<'_>,
    components: &[UnitSig],
    prelude: &HostPrelude,
    remote: Remote<'_>,
) -> Found {
    let me = b.component;
    let comp = &components[me];
    let var = |i: usize| {
        Thing::Member(
            me,
            comp.vars.get(i).map_or(String::new(), |v| v.name.clone()),
        )
    };
    let mut out = Found::default();
    walk(&b.body.stmts, &mut |n| {
        match n {
            Node::Stmt(s) => match s {
                Stmt::Assign {
                    place: Place::Var(i),
                    op,
                    ..
                } => {
                    // `+=` reads it too.
                    if op.is_some() {
                        out.reads.insert(var(*i));
                    }
                    out.changes.insert(var(*i));
                }
                // A place of the host's own: what its write node reads.
                Stmt::Assign {
                    place: Place::Host(p),
                    ..
                } => {
                    if let Some(r) = p.write.reads {
                        out.changes.insert(Thing::Named(r.into()));
                    }
                }
                Stmt::MapSet { var: i, .. } => {
                    out.changes.insert(var(*i));
                }
                Stmt::Emit { name, .. } => {
                    out.changes.insert(Thing::Named(format!("event {name}")));
                }
                _ => {}
            },
            Node::Expr(e) => match &e.kind {
                // A unique value taken out of its var changes it [A6].
                ExprKind::Var(i) if e.ty.is_unique() => {
                    out.changes.insert(var(*i));
                }
                ExprKind::Var(i) => {
                    out.reads.insert(var(*i));
                }
                ExprKind::Setting(i) => {
                    out.reads.insert(Thing::Member(
                        me,
                        comp.settings
                            .get(*i)
                            .map_or(String::new(), |s| s.name.clone()),
                    ));
                }
                ExprKind::MapKey { op, var: i, .. } => {
                    if *op == MapOp::Remove {
                        out.changes.insert(var(*i));
                    } else {
                        out.reads.insert(var(*i));
                    }
                }
                ExprKind::MapAll { var: i, .. } => {
                    out.reads.insert(var(*i));
                }
                ExprKind::ListEdit {
                    place: Place::Var(i),
                    ..
                } => {
                    out.changes.insert(var(*i));
                }
                ExprKind::ListEdit {
                    place: Place::Host(p),
                    ..
                } => {
                    if let Some(r) = p.write.reads {
                        out.changes.insert(Thing::Named(r.into()));
                    }
                }
                ExprKind::ConservedVar { op, var: i, .. } => {
                    if *op == ConservedUse::Value {
                        out.reads.insert(var(*i));
                    } else {
                        out.changes.insert(var(*i));
                    }
                }
                // A node of the host's own: what it says it reads.
                ExprKind::Host(h) => {
                    if let Some(r) = h.node.reads {
                        out.reads.insert(Thing::Named(r.into()));
                    }
                }
                ExprKind::NeedVar { component, var: v } => {
                    let c = usize::from(*component);
                    if let Some(name) = components.get(c).and_then(|c| c.vars.get(*v)) {
                        out.reads.insert(member(components, c, &name.name));
                    }
                }
                ExprKind::NeedSetting { component, setting } => {
                    let c = usize::from(*component);
                    if let Some(s) = components.get(c).and_then(|c| c.settings.get(*setting)) {
                        out.reads.insert(member(components, c, &s.name));
                    }
                }
                ExprKind::RemoteRead {
                    component,
                    member: m,
                    setting,
                    ..
                } => {
                    let c = usize::from(*component);
                    let name = components.get(c).and_then(|c| {
                        if *setting {
                            c.settings.get(*m).map(|s| s.name.clone())
                        } else {
                            c.vars.get(*m).map(|v| v.name.clone())
                        }
                    });
                    if let Some(name) = name {
                        out.reads.insert(member(components, c, &name));
                    }
                }
                ExprKind::HostCall { binding, .. } => {
                    if let Some(m) = prelude.binding(*binding) {
                        let name = format!(
                            "{}.{}",
                            crate::items::type_name(prelude, m.receiver),
                            m.name
                        );
                        if m.reads && m.kind != MemberKind::Set {
                            out.reads.insert(Thing::Named(name));
                        } else {
                            out.changes.insert(Thing::Named(name));
                        }
                    }
                }
                ExprKind::Call {
                    component, func, ..
                }
                | ExprKind::Start {
                    component, func, ..
                } => {
                    out.calls.insert((usize::from(*component), *func));
                }
                // On another entity: the mod's own function is what its body does;
                // another mod's, what its surface says [X4].
                ExprKind::RemoteCall {
                    component, func, ..
                } => {
                    let ci = usize::from(*component);
                    let Some(c) = components.get(ci) else {
                        return true;
                    };
                    let Some(f) = c.fns.get(*func) else {
                        return true;
                    };
                    match &c.foreign {
                        None => {
                            out.calls.insert((ci, *func));
                        }
                        Some(module) => {
                            let named = Thing::Named(format!("{module}.{}.{}", c.name, f.name));
                            let computes = f.getter.is_some()
                                || remote.deps.iter().any(|d| {
                                    &d.module == module
                                        && d.component == c.name
                                        && d.name == f.name
                                        && d.computes_only
                                });
                            if computes {
                                out.reads.insert(named);
                            } else {
                                out.changes.insert(named);
                            }
                        }
                    }
                }
                ExprKind::TraitCall {
                    trait_id,
                    method,
                    name,
                    ..
                } => {
                    let t = prelude.traits.get(usize::from(*trait_id));
                    let acts = t.and_then(|t| t.fns.get(*method)).is_none_or(|tf| tf.acts);
                    let named = Thing::Named(format!(
                        "{}.{name}",
                        t.map_or("", |t| crate::prelude::HostPrelude::bare(&t.name))
                    ));
                    if acts {
                        out.changes.insert(named);
                    } else {
                        out.reads.insert(named);
                    }
                }
                ExprKind::Mint { kind, .. } => {
                    let kind = prelude
                        .conserved_names
                        .get(usize::from(*kind))
                        .map_or("an amount".to_string(), |a| a.clone());
                    out.changes.insert(Thing::Named(format!("{kind}.mint")));
                }
                ExprKind::AddComponent { component, .. } => {
                    if let Some(c) = components.get(usize::from(*component)) {
                        out.changes.insert(Thing::Named(format!("adds {}", c.name)));
                    }
                }
                ExprKind::Random { .. } | ExprKind::RandomIn(_) => {
                    out.reads.insert(Thing::Named("random".into()));
                }
                _ => {}
            },
        }
        true
    });
    out
}

/// A var or a setting of component `c`: the mod's own by its index (named against
/// the function's component when the line is said), a dependency's by its mod.
fn member(components: &[UnitSig], c: usize, name: &str) -> Thing {
    match components.get(c).and_then(|c| c.foreign.as_ref()) {
        Some(module) => Thing::Named(format!("{module}.{}.{name}", components[c].name)),
        None => Thing::Member(c, name.to_string()),
    }
}

/// `surface` (a mod's `pub` surface, [`crate::interface::Interface::text`]) with each
/// `pub` unit's `pub fn` given the line `lines` says it on, just above it. `words` are
/// the words of the units' kinds (the profile's `kind_words(KindClass::Attached)`).
pub fn mark(surface: &str, lines: &BTreeMap<(String, String), String>, words: &[&str]) -> String {
    let mut out = String::with_capacity(surface.len());
    let mut unit: Option<String> = None;
    for line in surface.split_inclusive('\n') {
        let t = line.trim();
        if let Some(name) = unit_named(line, words) {
            unit = Some(name);
        } else if t == "}" {
            unit = None;
        } else if let Some(c) = &unit
            && let Some(name) = fn_named(t)
            && let Some(said) = lines.get(&(c.clone(), name.to_string()))
        {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(indent);
            out.push_str(said);
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

/// The functions of `surface` (a published interface) and what each line [`mark`]
/// wrote says they read and change, by unit and function name; `words` as for
/// [`mark`].
pub fn said(surface: &str, words: &[&str]) -> BTreeMap<(String, String), String> {
    let mut out = BTreeMap::new();
    let mut unit: Option<String> = None;
    let mut pending: Option<String> = None;
    for line in surface.lines() {
        let t = line.trim();
        if let Some(name) = unit_named(line, words) {
            unit = Some(name);
            pending = None;
            continue;
        }
        if t == "}" {
            unit = None;
            continue;
        }
        if t.starts_with(&format!("@{}(", marks::READS)) {
            pending = Some(t.to_string());
            continue;
        }
        if let (Some(c), Some(said)) = (&unit, pending.take())
            && let Some(name) = fn_named(t)
        {
            out.insert((c.clone(), name.to_string()), said);
        }
    }
    out
}

/// The unit a surface's line opens (`pub component Gauge {`, after its marks), of a
/// kind whose word is one of `words`.
fn unit_named(line: &str, words: &[&str]) -> Option<String> {
    if line.starts_with(char::is_whitespace) {
        return None;
    }
    let (_, rest) = marks::split_line(line);
    let rest = rest.strip_prefix("pub ")?;
    let rest = words
        .iter()
        .find_map(|w| rest.strip_prefix(&format!("{w} ")))?;
    rest.split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

/// The function a surface's line declares (`@computes_only pub fn level() -> int`).
fn fn_named(t: &str) -> Option<&str> {
    let (_, rest) = marks::split_line(t);
    let rest = rest
        .strip_prefix("deprecated(")
        .and_then(|r| r.split_once(") ").map(|(_, r)| r))
        .unwrap_or(rest);
    rest.strip_prefix("pub fn ")?
        .split('(')
        .next()
        .map(str::trim)
}
