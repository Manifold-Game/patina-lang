//! A narrower type on a value of a trait's event [T7; P0503], as on one of the mod's
//! own events (`event_filters.rs`): `on Alarm.rang(thing, by: Player, loud)` where
//! the trait's event gives `by: Entity` runs only when `by` is a player's body, and
//! is given the player; beside a handler for anything, that one takes the rest.
//! Client code hears only `sync` events, which carry no entity (C9), so there is
//! nothing there to narrow. Fails without an engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Linked;
use review_backend_support::*;

const ALARM: &str = "pub trait Alarm {
    event rang(by: Entity, loud: int)
}

pub component Bell: Alarm {
    pub fn ring(by: Entity) {
        emit rang(by, loud: 2)
    }
}
";

/// The mod: the trait and its offerer, and an `Ear` hearing the trait's event with
/// `handlers`.
fn ear(handlers: &str) -> String {
    format!(
        "{ALARM}
component Ear {{
    var players = 0
    var others = 0

{handlers}}}
"
    )
}

const BOTH: &str = "    on Alarm.rang(thing, by: Player, loud) {
        players += loud
    }

    on Alarm.rang(thing, by, loud) {
        others += loud
    }
";

const PLAYERS_ONLY: &str = "    on Alarm.rang(thing, by: Player, loud) {
        players += loud
    }
";

/// The errors building `src`: code and message.
fn errors(src: &str) -> Option<Vec<(&'static str, String)>> {
    let backend = backend()?;
    let b = build(&backend, &[("ear.pta", src)]);
    Some(
        b.diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| (d.code, d.message.clone()))
            .collect(),
    )
}

#[test]
fn a_player_filters_a_value_of_a_traits_event() {
    let Some(e) = errors(&ear(BOTH)) else { return };
    assert_eq!(e, vec![]);
    let Some(e) = errors(&ear(PLAYERS_ONLY)) else {
        return;
    };
    assert_eq!(e, vec![]);
}

/// Two handlers for players are one too many, and only an entity narrows.
#[test]
fn what_a_value_of_a_traits_event_cant_be() {
    let twice = ear(&format!(
        "{PLAYERS_ONLY}\n{}",
        PLAYERS_ONLY.replace("players", "others")
    ));
    let Some(e) = errors(&twice) else { return };
    assert_eq!(
        e,
        vec![("P0403", "`Ear` already handles `Alarm.rang`".to_string())]
    );
    let Some(e) = errors(&ear(
        "    on Alarm.rang(thing, by, loud: float) {\n        others += 1\n    }\n",
    )) else {
        return;
    };
    assert_eq!(
        e,
        vec![(
            "P0503",
            "`Alarm.rang`'s loud is an int, so it can't be a float".to_string()
        )]
    );
}

/// Client code's handler of a `sync` event has no entity to narrow: a `sync` event
/// carries what players' machines can read, never one of the world's entities
/// (P0406, C9), so a `Player` written for its value is still P0503.
#[test]
fn client_code_has_no_entity_of_a_sync_event_to_narrow() {
    let src = "component Health {
    sync event died(by: Entity)

    pub fn hurt(by: Entity) {
        emit died(by)
    }
}

client component Shown {
    needs health: Health

    on health.died(by: Player) {
        print(\"down\")
    }
}
";
    let Some(e) = errors(src) else { return };
    let codes: Vec<_> = e.iter().map(|(c, _)| *c).collect();
    assert_eq!(codes, vec!["P0406", "P0503"], "{e:#?}");
    assert_eq!(
        e[1].1,
        "`health.died`'s by is an Entity, so it can't be a Player"
    );
}

/// The entity the ear is on (the bell's, which raises the event: a trait's event is
/// handed to the hearer with the thing's entity), the one player's body and an
/// entity no player's.
const ON: (u64, u64) = (3, 30);
const BODY: (u64, u64) = (5, 50);
const STRANGER: (u64, u64) = (6, 60);

/// The mod built, on a host where one player is connected, whose body is [`BODY`],
/// and [`ON`] carries every part of the mod.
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

/// `rang(by, loud)` raised by the bell and heard on [`ON`], as the engine's handler
/// system hands a trait's event over: the thing, then its values' bytes.
fn rang(run: &mut Run<'_>, linked: &Linked, by: (u64, u64), loud: i64) {
    let name = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.clone())
        .find(|n| n.starts_with("patina.dispatch.Ear.trait.") && n.ends_with("Alarm.rang"))
        .expect("the dispatch of `rang`");
    let bytes = Bytes::default().uint(by.0).uint(by.1).int(loud).done();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    let offer = patina_manifold::decls::type_id(&format!("{MOD}:bell"));
    run.call(
        &name,
        &[
            Val::I32(1),
            Val::I64(ON.0 as i64),
            Val::I64(ON.1 as i64),
            Val::I64(offer as i64),
            Val::I64(0),
            Val::I64(i64::from(AT)),
            Val::I64(bytes.len() as i64),
        ],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

/// The ear's `players` and `others`, as its part holds them.
fn counts(run: &mut Run<'_>) -> Vec<u8> {
    run.host().parts[&(ON.0, part("ear"))].clone()
}

#[test]
fn the_handler_for_players_takes_a_players_body_and_the_other_the_rest() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("ear.pta", &ear(BOTH))]));
    let mut run = run_of(&linked);
    rang(&mut run, &linked, BODY, 3);
    assert_eq!(counts(&mut run), Bytes::default().int(3).int(0).done());
    rang(&mut run, &linked, STRANGER, 4);
    assert_eq!(counts(&mut run), Bytes::default().int(3).int(4).done());
}

#[test]
fn a_handler_for_players_alone_runs_for_none_else() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("ear.pta", &ear(PLAYERS_ONLY))]));
    let mut run = run_of(&linked);
    rang(&mut run, &linked, STRANGER, 4);
    assert_eq!(counts(&mut run), Bytes::default().int(0).int(0).done());
    rang(&mut run, &linked, BODY, 3);
    assert_eq!(counts(&mut run), Bytes::default().int(3).int(0).done());
}
