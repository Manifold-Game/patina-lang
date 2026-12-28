//! Two mods' stocks of one name are two stocks: neither is handed where the other is
//! wanted, and the bare name is neither's in a mod that uses both.

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::Db;
use patina_sema::interface::Interface;
use patina_toy::ToyHost;

fn db(deps: Vec<Interface>, script: &str) -> Db {
    let mut db = Db::new(ToyHost.backend() as Arc<dyn HostBackend>);
    db.set_interfaces(deps);
    db.set_file("scripts/a.pta", script.to_string());
    db
}

/// Each error mod `app` of `script` gets, using `mint` and `bank`: its code and message.
fn errors(script: &str) -> Vec<String> {
    let mint = "pub stock Coins

pub actor Press {
    pub fn strike(n: int) -> Coins => Coins.mint(n, reason: \"struck\")
}
";
    let bank = "pub stock Coins

pub actor Till {
    var kept: Coins = Coins.zero

    pub fn deposit(c: Coins) {
        kept.merge(c)
    }
}
";
    let deps = [("mint", mint), ("bank", bank)]
        .map(|(id, text)| {
            let mut db = db(vec![], text);
            let built = db.check(id, &ShapeLedger::default());
            assert!(
                !built.diagnostics.iter().any(|d| d.is_error()),
                "{id} builds"
            );
            db.interface(id)
        })
        .to_vec();
    db(deps, script)
        .check("app", &ShapeLedger::default())
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

#[test]
fn one_mods_stock_is_not_anothers() {
    assert_eq!(
        errors(
            "actor App {
    needs press: Press
    needs till: Till

    fn go() {
        till.deposit(press.strike(5))
    }
}
"
        ),
        ["P0301 `deposit`'s `c` must be a bank.Coins, but this is a mint.Coins"]
    );
}

#[test]
fn a_stock_two_dependencies_name_is_named_by_its_mod() {
    assert_eq!(
        errors(
            "actor App {
    var kept: Coins = Coins.zero
}
"
        ),
        ["P0609 `Coins` is a type of both `bank` and `mint`, so this can't say which."]
    );
}
