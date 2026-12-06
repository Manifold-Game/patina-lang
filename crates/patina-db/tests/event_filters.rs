//! A narrower type on a value of the mod's own events [T7; P0503]: `on
//! health.died(by: Player, at)` where the event gives `by: Entity` runs only when
//! `by` is a player's body, and is given the player. The most specific handler
//! runs: beside a handler for anything, the one for players takes a player's, the
//! other everything else; alone, it runs for players and nothing runs for anything
//! else. Fails without an engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Linked;
use review_backend_support::*;

const HEALTH: &str = "component Health {
    pub event died(by: Entity, at: int)

    pub fn hurt(amount: int, by: Entity) {
        emit died(by, at: amount)
    }
}
";

/// The mod: `Health`, and a `Watcher` beside it hearing its `died` with `handlers`.
fn watcher(handlers: &str) -> String {
    format!(
        "{HEALTH}
component Watcher {{
    needs health: Health
    var players = 0
    var others = 0

{handlers}}}
"
    )
}

const BOTH: &str = "    on health.died(by: Player, at) {
        players += at
    }

    on health.died(by, at) {
        others += at
    }
";

const PLAYERS_ONLY: &str = "    on health.died(by: Player, at) {
        players += at
    }
";

/// The errors building `src`: code and message.
fn errors(src: &str) -> Option<Vec<(&'static str, String)>> {
    let backend = backend()?;
    let b = build(&backend, &[("watch.pta", src)]);
    Some(
        b.diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| (d.code, d.message.clone()))
            .collect(),
    )
}

#[test]
fn a_player_filters_a_value_of_the_mods_own_event() {
    let Some(e) = errors(&watcher(BOTH)) else {
        return;
    };
    assert_eq!(e, vec![]);
    let Some(e) = errors(&watcher(PLAYERS_ONLY)) else {
        return;
    };
    assert_eq!(e, vec![]);
}

#[test]
fn what_a_value_of_the_mods_own_event_cant_be() {
    // Two handlers for players: the second would never run.
    let twice = format!(
        "{PLAYERS_ONLY}\n{}",
        PLAYERS_ONLY.replace("players", "others")
    );
    let Some(e) = errors(&watcher(&twice)) else {
        return;
    };
    assert_eq!(
        e,
        vec![(
            "P0403",
            "`Watcher` already handles `health.died`".to_string()
        )]
    );
    // An event that gives a `Player` is heard for players alone: a second handler
    // writing `Player` is the same handler.
    let src = watcher(&format!(
        "{PLAYERS_ONLY}\n    on health.died(by, at) {{\n        others += at\n    }}\n"
    ))
    .replace("event died(by: Entity", "event died(by: Player")
    .replace(
        "hurt(amount: int, by: Entity)",
        "hurt(amount: int, by: Player)",
    );
    let Some(e) = errors(&src) else {
        return;
    };
    assert_eq!(
        e,
        vec![(
            "P0403",
            "`Watcher` already handles `health.died`".to_string()
        )]
    );
    // Only an entity narrows, and only to a player.
    let Some(e) = errors(&watcher(
        "    on health.died(by, at: float) {\n        others += 1\n    }\n",
    )) else {
        return;
    };
    assert_eq!(
        e,
        vec![(
            "P0503",
            "`health.died`'s at is an int, so it can't be a float".to_string()
        )]
    );
}

/// The entity the watcher is on, and the one player's body.
const ON: (u64, u64) = (3, 30);
const BODY: (u64, u64) = (5, 50);
const STRANGER: (u64, u64) = (6, 60);

/// The watcher's mod built, on a host where one player is connected, whose body is
/// [`BODY`], and [`ON`] carries every part of the mod.
fn run_of(linked: &Linked) -> Run<'_> {
    let backend = backend().expect("an engine");
    let decls = declared(&backend, linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, ON.0, false);
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some(BODY),
        }]
    });
    Run::new(linked, h)
}

/// `died(by, at)` heard on [`ON`], as the engine's handler system hands the event's
/// values over: their bytes.
fn died(run: &mut Run<'_>, linked: &Linked, by: (u64, u64), at: i64) {
    let name = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.clone())
        .find(|n| n.starts_with("patina.dispatch.Watcher.") && n.ends_with("health.died"))
        .expect("the dispatch of `died`");
    let bytes = Bytes::default().uint(by.0).uint(by.1).int(at).done();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    run.call(
        &name,
        &[
            Val::I32(1),
            Val::I64(ON.0 as i64),
            Val::I64(ON.1 as i64),
            Val::I64(i64::from(AT)),
            Val::I64(0),
        ],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

/// The watcher's `players` and `others`, as its part holds them.
fn counts(run: &mut Run<'_>) -> Vec<u8> {
    run.host().parts[&(ON.0, part("watcher"))].clone()
}

#[test]
fn the_handler_for_players_takes_a_players_body_and_the_other_the_rest() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", &watcher(BOTH))]));
    let mut run = run_of(&linked);
    died(&mut run, &linked, BODY, 3);
    assert_eq!(counts(&mut run), Bytes::default().int(3).int(0).done());
    died(&mut run, &linked, STRANGER, 4);
    assert_eq!(counts(&mut run), Bytes::default().int(3).int(4).done());
}

#[test]
fn a_handler_for_players_alone_runs_for_none_else() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", &watcher(PLAYERS_ONLY))]));
    let mut run = run_of(&linked);
    died(&mut run, &linked, STRANGER, 4);
    assert_eq!(counts(&mut run), Bytes::default().int(0).int(0).done());
    died(&mut run, &linked, BODY, 3);
    assert_eq!(counts(&mut run), Bytes::default().int(3).int(0).done());
}

/// The script of the end-to-end test (`e2e/manifold/tests/event_filters.rs`), which
/// runs on a Manifold server: it builds here.
const E2E: &str = r#"component Health {
    var hurts = 0
    pub event died(by: Entity, at: int)

    pub fn hurt(amount: int, by: Entity) {
        hurts += 1
        emit died(by, at: amount)
    }
}

component Watcher {
    needs health: Health
    sync var runs = 0
    sync var players = 0
    sync var others = 0

    on tick {
        if runs > 0 {
            return
        }
        runs += 1
        health.hurt(3, by: entity)
    }

    on health.died(by: Player, at) {
        players += at
    }

    on health.died(by, at) {
        others += at
    }
}
"#;

#[test]
fn the_end_to_end_script_builds() {
    let Some(e) = errors(E2E) else { return };
    assert_eq!(e, vec![]);
}
