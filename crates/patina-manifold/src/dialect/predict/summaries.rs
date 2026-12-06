//! Each function's summary of what predicted code can't do and the effects it makes,
//! closed over the calls between the mod's functions.

use std::collections::BTreeMap;

use patina_syntax::TextRange;

use patina_sema::items::ComponentSig;
use patina_sema::prelude::Predicted;
use patina_sema::summary::{Call, summarize_by};

use super::walk::{Op, Pass, Walk, Whose, passed};
use super::{BodyIn, CURRENT, Summary, Unsafe, Which, a_kind, var_field};

/// What a call between two of the mod's functions carries, for [`absorb`]: the
/// callee, what is passed at each of its parameters, and where the call is.
struct Edge {
    callee: (usize, usize),
    passes: Vec<Whose>,
    at: TextRange,
}

/// The callee's summary `cs`, folded into its caller's `s` through the call `edge`:
/// the caller is as unsafe as what it calls (the first reason it is, kept), and
/// makes its effects too. Whether `s` changed.
fn absorb(s: &mut Summary, cs: &Summary, edge: &Edge, components: &[ComponentSig]) -> bool {
    let name = &components[edge.callee.0].fns[edge.callee.1].name;
    let through = |u: &Unsafe| Unsafe {
        what: format!("calls `{name}`, which {}", u.what),
        file: u.file.clone(),
        range: u.range,
    };
    let mut changed = false;
    for (mine, theirs) in [
        (&mut s.unsafe_, &cs.unsafe_),
        (&mut s.synced, &cs.synced),
        (&mut s.aims, &cs.aims),
        (&mut s.through_trait, &cs.through_trait),
    ] {
        if mine.is_none()
            && let Some(u) = theirs
        {
            *mine = Some(through(u));
            changed = true;
        }
    }
    // What the callee asks of a parameter, it asks of what this function passes
    // there: its own parameter, the handler's body, or another entity.
    for &i in &cs.on_params {
        match edge.passes.get(i).copied().unwrap_or(Whose::Other) {
            Whose::Own => {}
            Whose::Param(j) => {
                if !s.on_params.contains(&j) {
                    s.on_params.push(j);
                    changed = true;
                }
            }
            Whose::Other => {
                if s.unsafe_.is_none() {
                    s.unsafe_ = Some(Unsafe {
                        what: format!("calls `{name}` on another entity"),
                        file: s.file.clone(),
                        range: edge.at,
                    });
                    changed = true;
                }
            }
        }
    }
    for e in &cs.effects {
        if !s.effects.contains(e) {
            s.effects.push(e.clone());
            changed = true;
        }
    }
    changed
}

/// Every function's summary, closed over the calls between them: a function is as
/// unsafe as what it calls, and makes their effects too.
pub(super) fn of_functions(
    pass: &Pass<'_>,
    bodies: &[BodyIn<'_>],
) -> BTreeMap<(usize, usize), Summary> {
    let components = pass.components;
    let prelude = pass.prelude;
    let mod_id = pass.mod_id;
    // Every function's summary, then closed over the calls between them.
    let mut summaries: BTreeMap<(usize, usize), Summary> = BTreeMap::new();
    for b in bodies {
        let Which::Fn(fi) = b.which else { continue };
        CURRENT.with(|c| c.set(b.component));
        let mut s = Summary {
            file: b.file.to_string(),
            ..Summary::default()
        };
        let comp = &components[b.component];
        {
            let mut found = |op: Op, at: TextRange, in_server: bool, _stmt: TextRange| {
                if in_server {
                    return;
                }
                let what = match &op {
                    Op::ReadPlain(i) => {
                        Some(format!("reads `{}`, a plain var", comp.vars[*i].name))
                    }
                    Op::ReadServerSetting(i, kind) => Some(format!(
                        "reads `{}`, which names {}, known only to the server",
                        comp.settings[*i].name,
                        a_kind(kind)
                    )),
                    Op::WritePlain(i) => {
                        Some(format!("changes `{}`, a plain var", comp.vars[*i].name))
                    }
                    Op::WriteSynced(i) => {
                        let (key, field) = var_field(prelude.key_ns(mod_id), comp, *i);
                        s.effects.push((0, key, field));
                        if s.synced.is_none() {
                            s.synced = Some(Unsafe {
                                what: format!("changes `{}`, which is synced", comp.vars[*i].name),
                                file: b.file.to_string(),
                                range: at,
                            });
                        }
                        None
                    }
                    Op::Host {
                        name,
                        class,
                        target,
                        key,
                    } => {
                        if let Some(e) = pass.host_effect(target.as_deref(), key.as_deref()) {
                            s.effects.push(e);
                        }
                        (*class == Predicted::Server).then(|| format!("calls `{name}`"))
                    }
                    Op::Remote(f) => Some(format!("calls `{f}` on another entity")),
                    Op::HostOther(f) => Some(format!("calls `{f}` on another entity")),
                    Op::WithOther(c) => Some(format!("checks whether another entity has {c}")),
                    Op::Emit(e) => Some(format!("emits `{e}`")),
                    Op::Start => Some("starts a task".into()),
                    Op::Query => Some("asks `world.all`".into()),
                    Op::ModLoaded(id) => Some(format!("asks whether `{id}` loaded")),
                    Op::Trait(f) => {
                        let what = format!("calls `{f}` through a trait");
                        if s.through_trait.is_none() {
                            s.through_trait = Some(Unsafe {
                                what: what.clone(),
                                file: b.file.to_string(),
                                range: at,
                            });
                        }
                        Some(what)
                    }
                    Op::Amount => Some("moves amounts".into()),
                    Op::Wait => Some("waits".into()),
                    Op::Call(c, f, passes) => {
                        s.calls.push((*c as usize, *f, passes.clone(), at));
                        None
                    }
                    Op::OnParam(i) => {
                        if !s.on_params.contains(i) {
                            s.on_params.push(*i);
                        }
                        None
                    }
                    Op::Aim(_) => {
                        if s.aims.is_none() {
                            s.aims = Some(Unsafe {
                                what: "reads `aim`".into(),
                                file: b.file.to_string(),
                                range: at,
                            });
                        }
                        None
                    }
                    Op::TagWrite {
                        name, own: false, ..
                    } => Some(format!("changes a tag on another entity (`{name}`)")),
                    Op::SetOuter(_) | Op::PassesHit | Op::TagWrite { .. } => None,
                };
                if let Some(what) = what
                    && s.unsafe_.is_none()
                {
                    s.unsafe_ = Some(Unsafe {
                        what,
                        file: b.file.to_string(),
                        range: at,
                    });
                }
            };
            let mut w = Walk {
                params: passed(b),
                under_with: false,
                in_server: false,
                stmt: b.body.range,
                server_locals: Vec::new(),
                hit_locals: Vec::new(),
                found: &mut found,
            };
            pass.walk_stmts(&mut w, &b.body.stmts, true);
        }
        summaries.insert((b.component, fi), s);
    }
    // Close over calls: a function is as unsafe as what it calls, and makes their
    // effects too. The summaries fold in key order, each one's calls in order.
    let keys: Vec<(usize, usize)> = summaries.keys().copied().collect();
    let calls: Vec<Vec<Call<Edge>>> = summaries
        .values()
        .map(|s| {
            s.calls
                .iter()
                .map(|(cc, cf, passes, call_at)| Call {
                    callee: keys.binary_search(&(*cc, *cf)).ok(),
                    edge: Edge {
                        callee: (*cc, *cf),
                        passes: passes.clone(),
                        at: *call_at,
                    },
                })
                .collect()
        })
        .collect();
    let own: Vec<Summary> = std::mem::take(&mut summaries).into_values().collect();
    let closed = summarize_by(own, &calls, |s, cs, edge| {
        cs.is_some_and(|cs| absorb(s, cs, edge, components))
    });
    let summaries: BTreeMap<(usize, usize), Summary> = keys.into_iter().zip(closed).collect();
    summaries
}

/// Which of the mod's functions predicted code in another mod may call: those
/// whose code, closed over what it calls, does only what both machines answer,
/// and asks the press's reaction for nothing, or only of its first parameter
/// (an `extend`'s `self`) [K3; base-lib-4].
pub(super) fn predictable(
    summaries: &BTreeMap<(usize, usize), Summary>,
    components: &[ComponentSig],
) -> BTreeMap<(usize, usize), patina_sema::items::Predictable> {
    // Which of the mod's functions predicted code in another mod may call: those
    // whose code, closed over what it calls, does only what both machines answer,
    // and asks the press's reaction for nothing, or only of its first parameter
    // (an `extend`'s `self`) [K3; base-lib-4].
    summaries
        .iter()
        .filter(|(k, s)| {
            let (c, f) = **k;
            s.unsafe_.is_none()
                && s.through_trait.is_none()
                && s.synced.is_none()
                && s.aims.is_none()
                && !components[c].fns[f].waits
        })
        .filter_map(|(k, s)| match s.on_params.as_slice() {
            [] => Some((*k, patina_sema::items::Predictable::Yes)),
            [0] => Some((*k, patina_sema::items::Predictable::OnFirst)),
            _ => None,
        })
        .collect()
}
