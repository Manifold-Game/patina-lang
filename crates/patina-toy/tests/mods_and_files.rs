//! Decided rules (`docs/decisions.md`) that a conformance program, one file of one
//! mod on the toy, can't show: a dependent built against a dependency's `pub`
//! surface, and a mod of several files, as the toy's build makes them.

mod support {
    // Each test target uses only some of the shared support.
    #[allow(dead_code)]
    pub mod toy;
}

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::Db;
use patina_sema::interface::Interface;
use patina_toy::ToyHost;

const BANK: &str = "pub actor Bank {
    pub event stored(coins: int)
    event audited()

    pub fn store(coins: int) {
        emit stored(coins: coins)
        emit audited()
    }

    on audited() {
        print(\"the bank hears its own audit\")
    }
}
";

fn bank() -> Interface {
    let mut db = Db::new(ToyHost.backend() as Arc<dyn HostBackend>);
    db.set_file("scripts/bank.pta", BANK.to_string());
    let built = db.build("bank", &ShapeLedger::default());
    assert!(!built.has_errors(), "{:?}", built.diagnostics);
    db.interface("bank")
}

/// The toy, or the toy less the members it carries events to their handlers with
/// (`guest.mods.raise` and `hear`) when not `events`.
fn toy(events: bool) -> Arc<dyn HostBackend> {
    match events {
        true => ToyHost.backend(),
        false => support::toy::toy_without(&[support::toy::EVENT_LINES, support::toy::FIRED_LINES]),
    }
}

/// The errors of a mod `teller` that hears `handler` of its `Bank`, on the toy
/// carrying events between mods or not (`events`).
fn hearing(handler: &str, events: bool) -> Vec<String> {
    let mut db = Db::new(toy(events));
    db.set_interfaces(vec![bank()]);
    db.set_file(
        "scripts/teller.pta",
        format!(
            "actor Teller {{
    needs vault: Bank
    var heard = 0

    {handler} {{
        heard += 1
    }}
}}
"
        ),
    );
    db.build("teller", &ShapeLedger::default())
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

/// An event a unit emits reaches handlers in its own mod (the bank hears its own
/// `audited`), and another mod finds it only when it is a `pub event`: across mods
/// only `pub` things exist (X4). The toy carries events between mods, so a handler
/// of the `pub event` builds, while the private one isn't there at all; a host
/// that runs no handlers of events (no `guest.mods.raise`)
/// refuses the handler as its limit (P0984).
#[test]
fn another_mod_finds_a_pub_event_and_not_a_private_one() {
    let public = hearing("on vault.stored(coins: int)", true);
    assert!(public.is_empty(), "a `pub event` is heard: {public:?}");
    let private = hearing("on vault.audited()", true);
    assert!(
        private.len() == 1 && !private[0].starts_with("P0984 "),
        "a private event isn't there: {private:?}"
    );
    let limited = hearing("on vault.stored(coins: int)", false);
    assert!(
        limited.len() == 1 && limited[0].starts_with("P0984 this host runs no handlers of events"),
        "a host that carries no events to handlers refuses it: {limited:?}"
    );
}

/// A call of another mod's function that waits pauses the caller until the
/// callee's own task gives the result: the toy carries that answer between runs
/// (`guest.tasks.signals`), so the call builds there; a host that doesn't refuses
/// it at the call (P0980).
#[test]
fn another_mods_waiting_function_is_called_where_answers_are_carried() {
    // The dependency is built on the toy; its interface is the same on any host.
    let belts = || {
        let mut db = Db::new(ToyHost.backend() as Arc<dyn HostBackend>);
        db.set_file(
            "scripts/belts.pta",
            "pub actor Belt {
    pub fn settle() -> int {
        wait 0.1s
        return 1
    }
}
"
            .to_string(),
        );
        let built = db.build("belts", &ShapeLedger::default());
        assert!(!built.has_errors(), "{:?}", built.diagnostics);
        db.interface("belts")
    };
    let door = |host: Arc<dyn HostBackend>| -> Vec<String> {
        let mut db = Db::new(host);
        db.set_interfaces(vec![belts()]);
        db.set_file(
            "scripts/door.pta",
            "actor Door {
    needs belt: Belt

    fn shut() {
        let n = belt.settle()
        print(\"{n}\")
    }
}
"
            .to_string(),
        );
        db.build("door", &ShapeLedger::default())
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| format!("{} {}", d.code, d.message))
            .collect()
    };
    let carried = door(ToyHost.backend());
    assert!(carried.is_empty(), "{carried:?}");
    let limited = door(support::toy::toy_without(&[support::toy::SIGNAL_LINES]));
    assert!(
        limited.len() == 1 && limited[0].starts_with("P0980 `settle` is `belts`'s and waits"),
        "{limited:?}"
    );
}

/// A file may declare `fn` and `let` at its top, beside its items; any of the mod's
/// code calls such a function and reads such a constant by its bare name, from any
/// file (D4).
#[test]
fn a_top_level_function_and_constant_are_read_from_another_file() {
    let mut db = Db::new(ToyHost.backend() as Arc<dyn HostBackend>);
    db.set_file(
        "scripts/rules.pta",
        "let bonus = 5

fn doubled(n: int) -> int {
    return n * 2
}
"
        .to_string(),
    );
    db.set_file(
        "scripts/scorer.pta",
        "actor Scorer {
    var score = 0

    on start {
        score = doubled(bonus)
    }
}
"
        .to_string(),
    );
    let built = db.build("game", &ShapeLedger::default());
    assert!(built.diagnostics.is_empty(), "{:?}", built.diagnostics);
    assert!(built.linked.is_some(), "it builds");
    // A name no file declares is still an error: the other file's names are read,
    // not every name.
    db.set_file(
        "scripts/scorer.pta",
        "actor Scorer {
    var score = 0

    on start {
        score = tripled(bonus)
    }
}
"
        .to_string(),
    );
    assert!(db.build("game", &ShapeLedger::default()).has_errors());
}
