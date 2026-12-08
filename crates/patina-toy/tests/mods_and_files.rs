//! Decided rules (`docs/decisions.md`) that a conformance program, one file of one
//! mod on the toy, can't show: a dependent built against a dependency's `pub`
//! surface, and a mod of several files, as the toy's build makes them.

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

/// The errors of a mod `teller` that hears `handler` of its `Bank`.
fn hearing(handler: &str) -> Vec<String> {
    let mut db = Db::new(ToyHost.backend() as Arc<dyn HostBackend>);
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
/// `audited`), and handlers in other mods only when it is a `pub event`: across mods
/// only `pub` things exist (X4).
#[test]
fn another_mod_hears_a_pub_event_and_not_a_private_one() {
    assert_eq!(
        hearing("on vault.stored(coins: int)"),
        Vec::<String>::new(),
        "a `pub event` is heard"
    );
    let private = hearing("on vault.audited()");
    assert_eq!(private.len(), 1, "{private:?}");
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
