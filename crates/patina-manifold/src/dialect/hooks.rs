//! What a brain's hooks may do [H3, H4], checked over the core's summary of what
//! each function does, closed over the functions of the mod it calls
//! ([`patina_sema::purity`]).
//!
//! - **A score, a condition and a target compute only** [H3]. The engine calls
//!   them in its `read` mode, often several times a second, and their answer must
//!   not depend on how often. What counts as a change is the core's
//!   ([`patina_sema::purity::changes`]). The error is at the first change in source
//!   order: at the change itself when it is in the hook's body, else at the call
//!   that leads to it, naming the function that changes.
//! - **A task** [H4] waits for a time or for a call: `wait until` is refused in one
//!   in this compiler, since a paused task wakes only when its wait is over. And it
//!   starts no task: a task belongs to the brain. Both are found through the calls
//!   it makes too.

use std::collections::{BTreeMap, BTreeSet};

use patina_sema::brains::{Candidate, HookMember, SlotShape};
use patina_sema::diag::Diagnostic;
use patina_sema::items::ComponentSig;
use patina_sema::purity::{Act, Purity, changes, name_in, removal};

/// Which rule a hook is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    /// A score, a condition or a target: it computes only.
    Computes,
    /// A task: no `wait until`, no `start`.
    Task,
}

/// What a task may not do: wait until something is true, wait for an event, or
/// start a task.
fn task_refuses(act: &Act) -> bool {
    matches!(act, Act::Wait { until: true } | Act::WaitEvent | Act::Start)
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

/// What a rule refuses a hook's code to do.
type Refuses = dyn Fn(&Act) -> bool;

/// Check the mod's hooks: each score, condition and target computes only, and
/// each task neither waits until something is true nor starts a task (module
/// docs). `texts` are the mod's files, by path, for where a message points and
/// what a fix removes.
pub fn check(
    components: &[ComponentSig],
    purity: &Purity<'_>,
    texts: &BTreeMap<String, String>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let task_bad = purity.closure(task_refuses);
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
            let Some(j) = purity.body(ci, fi) else {
                continue;
            };
            let (bad, refuses): (&[bool], &Refuses) = match rule {
                Rule::Computes => (purity.changing(), &changes),
                Rule::Task => (&task_bad, &task_refuses),
            };
            if !bad[j] || !told.insert((ci, fi, rule)) {
                continue;
            }
            let Some(e) = purity.first(bad, refuses, j) else {
                continue;
            };
            let b = &purity.bodies()[j];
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
            let through = purity.through(components, texts, refuses, bad, e);
            let d = match rule {
                Rule::Computes => {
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
                        if purity.body(cc, cf).is_some_and(|k| {
                            let (what, _, _) = purity.chain(components, texts, refuses, bad, k);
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
            out.push(d.in_file(b.file));
        }
    }
    out
}
