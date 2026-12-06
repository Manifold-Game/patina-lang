//! Manifold's rules for one body as the checker reads it: what it keeps of the body
//! ([`BodyState`], from [`enter`]), what it says of an effect where it is written
//! ([`effect`]), the members only players have ([`player_only`]), and the body's end
//! ([`finish`]: the timer's run, those members' errors, block properties in range).

use patina_sema::BodyRef;
use patina_sema::Diagnostic;
use patina_sema::dialect::{BodyApi, BodyHead, BodyStart, EffectAtom, Verdict, WaitStage};
use patina_sema::kinds::KindClass;
use patina_sema::thir::{BodyKind, Expr, LocalId, Stmt};
use patina_sema::ty::Ty;
use patina_syntax::{SyntaxToken, TextRange};

use crate::kinds::ManifoldKinds;

/// What Manifold keeps of a body while the checker reads it.
#[derive(Debug, Default)]
pub struct BodyState {
    /// A `predicted on` handler: `server { }` may stand in it, and its code can't
    /// wait [P2].
    predicted: bool,
    /// An `on catch_up`'s code: it runs once, before anyone sees what came back,
    /// so it can't wait [B5, dec:1342].
    catch_up: bool,
    /// The function is one a brain names as a task [H4]: its name. Every way out
    /// says how it went.
    task: Option<String>,
    /// Uses of members only players have on an unfiltered `Entity` parameter: the
    /// parameter, the member and whether it was called [F2].
    player_only: Vec<(LocalId, String, bool)>,
}

/// A body's start: what Manifold keeps of it, and whether its code may wait.
pub fn enter(head: &BodyHead<'_>) -> BodyStart {
    let unit = head.unit;
    let mut s = BodyState::default();
    match head.which {
        BodyRef::Handler(i) => {
            let sig = &unit.handlers[i];
            s.predicted = sig.predicted.is_some();
            s.catch_up = sig.event == "catch_up";
        }
        BodyRef::Fn(i) if head.handler_fn => {
            s.catch_up = unit.fns[i]
                .of_handler
                .is_some_and(|hi| unit.handlers[hi].event == "catch_up");
        }
        // A function a brain names as a task [H4].
        BodyRef::Fn(i)
            if unit.hooks.iter().any(|h| {
                h.shape == patina_sema::brains::SlotShape::Task
                    && h.member == patina_sema::brains::HookMember::Fn(i)
            }) =>
        {
            s.task = Some(unit.fns[i].name.clone());
        }
        _ => {}
    }
    BodyStart {
        // Predicted code, client code and `on catch_up` never wait [P2, P6, B5].
        waits: unit.client.is_none() && !s.predicted && !s.catch_up,
        // Predicted code runs ahead on the player's machine outside `server { }`.
        ahead: s.predicted,
        state: Box::new(s),
    }
}

/// What Manifold says of `atom`, written at `at`, in the body `api` checks.
pub fn effect(api: &mut BodyApi<'_>, atom: &EffectAtom<'_>, at: TextRange) -> Verdict {
    let refused = match *atom {
        EffectAtom::Wait { stage, what } => wait(api, stage, what, at),
        EffectAtom::Context(word) => {
            context(api, word, at);
            false
        }
        EffectAtom::LeaveContext(word) => {
            api.report(Diagnostic::error(
                "P0919",
                at,
                format!("`{word}` can't reach out of `server {{ }}` to the loop around it"),
            )
            .help("the player's machine skips the block, so the loop would go on there: decide in the loop, outside the block"));
            true
        }
        EffectAtom::Assign {
            ty: Ty::Conserved(am),
            name,
        } => {
            let coins = api.names().amounts[am as usize].to_ascii_lowercase();
            api.report(Diagnostic::error(
                            "P0707",
                            at,
                            format!("`{name}` holds {coins}, which can only be minted or merged, never added to or set."),
                        )
                        .help(format!("merge an amount into it: `{name}.merge(…)`")));
            true
        }
        EffectAtom::HostCall(member) => {
            if matches!(
                member.target.as_deref(),
                Some("Team.join" | "Team.leave" | "Team.disband")
            ) {
                team_change(api, &member.name, at);
            }
            false
        }
        EffectAtom::NoValue { end } => match state(api).task.clone() {
            Some(name) => {
                let d = task_way_out(&name, at);
                api.report(if end {
                    d
                } else {
                    d.fix("Return .failed", TextRange::empty(at.end), " .failed")
                });
                true
            }
            None => false,
        },
        _ => false,
    };
    if refused {
        Verdict::Refused
    } else {
        Verdict::Pass
    }
}

/// Manifold's state for the body `api` checks.
fn state<'s>(api: &'s mut BodyApi<'_>) -> &'s mut BodyState {
    api.state::<BodyState>()
        .expect("Manifold's dialect began the body")
}

/// Whether a wait, at `stage` of the core's check of it, is refused by Manifold's
/// rules (and said why).
fn wait(api: &mut BodyApi<'_>, stage: WaitStage, what: &str, at: TextRange) -> bool {
    let handler = api.kind() == BodyKind::Handler;
    let timer = api.is_timer();
    match stage {
        // A task an item starts belongs to the item, and ends when the item stops
        // being active; its handlers' own code doesn't wait yet [O6; items-1].
        WaitStage::Body
            if api.unit().is(KindClass::PerHandleWithState)
                && (timer || handler || api.is_handler_fn()) =>
        {
            api.report(Diagnostic::error(
                "P0882",
                at,
                format!("{what}, and an item's handler doesn't wait in this compiler yet"),
            )
            .help("put the waiting part in a function and `start` it: the task belongs to the item, and ends when it stops being active"));
            true
        }
        WaitStage::Code if state(api).catch_up && (handler || api.is_handler_fn()) => {
            api.report(Diagnostic::error(
                    "P0885",
                    at,
                    format!("{what}, and `on catch_up` can't wait: it runs once, as what was away comes back"),
                )
                .help("change the state at once, from `missed` and `away`; to do something over time, `start` a function that waits"));
            true
        }
        WaitStage::Statement if state(api).predicted => {
            // Designed (examples/scripts/08-grapple/mistakes/q2): the fix takes
            // the wait's statement out.
            let stmt = api.stmt_range();
            api.report(Diagnostic::error("P0838", at, "`predicted` code can't `wait`.")
                    .help("If the server disagrees, the player's machine must undo it at once. For something over time, use an engine motion or a timer.")
                    .fix("Remove the wait", stmt, String::new()));
            true
        }
        // Editor code never waits [E4, E5]: the editor's check says so at the
        // wait itself (P0951), as it does in an editor's function.
        WaitStage::Statement => (timer || handler) && api.unit().on_editor(),
        WaitStage::Run if timer && api.unit().is(KindClass::PerHandle) => {
            api.report(Diagnostic::error(
                    "P0806",
                    at,
                    format!("{what}, and a block's timer can't wait in this compiler yet"),
                )
                .help("put the waiting part in a function and `start` it: the task is owned by the block's cell"));
            true
        }
        _ => false,
    }
}

/// `server { }` opens [P2]: only in a predicted handler, and not inside another.
fn context(api: &mut BodyApi<'_>, word: &str, at: TextRange) {
    if !state(api).predicted {
        api.report(Diagnostic::error(
                            "P0831",
                            at,
                            format!("`{word} {{ }}` belongs in a predicted handler: everything else already runs only on the server"),
                        )
                        .help("take the block's lines out of it"));
    } else if api.in_context() {
        api.report(Diagnostic::error(
            "P0840",
            at,
            format!("this is already inside `{word} {{ }}`"),
        ));
    }
}

/// `team.join(p)`, `team.leave(p)` and `team.disband()` [M6; client-team]:
/// membership is the team's own state, so only its components change it: the
/// code of a component that is a team kind, its key declared in the mod's
/// `data/team_kinds/` (P0871).
fn team_change(api: &mut BodyApi<'_>, name: &str, at: TextRange) {
    let prelude = api.prelude();
    let unit = api.unit();
    let key = format!(
        "{}:{}",
        prelude.key_ns(&prelude.module),
        patina_sema::items::snake(&unit.name)
    );
    if unit.is_attached() && api.assets().has(&key, "team_kind") {
        return;
    }
    let comp = unit.name.clone();
    let name = name.to_string();
    api.report(
        Diagnostic::error(
            "P0871",
            at,
            format!(
                "`{name}` changes a team's members, which only a team kind's component does, and `{comp}` isn't one"
            ),
        )
        .help(format!(
            "declare `{key}` in `data/team_kinds/` to make `{comp}` a kind of team, or have that kind's component do it"
        )),
    );
}

/// A way out of a task that doesn't say how it went: a bare `return`, or the end
/// of its body [H4].
fn task_way_out(name: &str, at: TextRange) -> Diagnostic {
    Diagnostic::error(
        "P0493",
        at,
        format!("`{name}` is a task: every way out says how it went."),
    )
    .help("Return `.done` or `.failed`, so the brain knows whether to carry on or choose again.")
}

/// A member the host gives `receiver`'s type none of: one only players have, on a
/// handler's parameter that could be any entity, is kept for the error said once
/// per parameter at the body's end [F2]. `Some` when it is one.
pub fn player_only(
    api: &mut BodyApi<'_>,
    receiver: &Expr,
    n: &SyntaxToken,
    called: bool,
) -> Option<Expr> {
    let id = api.unfiltered_param(receiver)?;
    api.prelude().member(api.prelude().narrowed(), &n.text)?;
    state(api).player_only.push((id, n.text.clone(), called));
    Some(Expr::error(n.range))
}

/// One error per unfiltered `Entity` parameter used for what only players have
/// [F2].
fn player_only_errors(api: &mut BodyApi<'_>) {
    let uses = std::mem::take(&mut state(api).player_only);
    let event = api.event().to_string();
    let mut seen: Vec<LocalId> = Vec::new();
    for (id, _, _) in &uses {
        if !seen.contains(id) {
            seen.push(*id);
        }
    }
    for id in seen {
        let local = api.local(id).clone();
        let mut named_uses: Vec<(bool, String)> = Vec::new();
        for (x, m, called) in &uses {
            if *x == id && !named_uses.iter().any(|(_, u)| u == m) {
                named_uses.push((*called, m.clone()));
            }
        }
        // Calls first, then fields.
        named_uses.sort_by_key(|(called, _)| !*called);
        let named: Vec<String> = named_uses
            .iter()
            .map(|(_, m)| format!("`{}.{m}`", local.name))
            .collect();
        let list = match named.as_slice() {
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            [] => continue,
        };
        let thing = noun(&api.unit().name);
        let verb = format!("{event}s");
        api.report(
            Diagnostic::error(
                "P0505",
                local.range,
                format!(
                    "`{}` could be any entity, but this block calls {list}, which only players have.",
                    local.name
                ),
            )
            .help(format!(
                "Add `: Player` so this block only runs when a player {verb} the {thing}."
            ))
            .fix(
                "Add : Player",
                TextRange::empty(local.range.end),
                ": Player".to_string(),
            ),
        );
    }
}

/// What a component is, for messages: its name's last word (`LockedDoor` is a door).
fn noun(component: &str) -> String {
    let start = component
        .char_indices()
        .filter(|(_, c)| c.is_ascii_uppercase())
        .map(|(i, _)| i)
        .next_back()
        .unwrap_or(0);
    component[start..].to_ascii_lowercase()
}

/// The body's end: a timer's code is wrapped in its run [T5, B4], a handler's uses
/// of what only players have are said [F2], and a block's properties are kept in
/// range on a body with no other error [B2].
pub fn finish(api: &mut BodyApi<'_>, stmts: &mut Vec<Stmt>) {
    if let Some(h) = api.timer_handler() {
        *stmts = super::timers::run(api, h, std::mem::take(stmts));
    }
    if api.kind() == BodyKind::Handler {
        player_only_errors(api);
    }
    if !api.typed() || !api.unit().is_block() {
        return;
    }
    let found = super::ranges::check(&super::ranges::BodyIn {
        component: api.unit(),
        event: api.event(),
        params: api.params(),
        stmts,
        code: api.code(),
        prelude: api.prelude(),
    });
    for d in found {
        api.report_finding(d);
    }
}
