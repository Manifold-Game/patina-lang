//! Rung 11, stage 5, what needs no change to the engine: `random(in:)`,
//! `ItemStack.mint` and a stack's `burn` link onto the engine's functions
//! (`world-time.random`, `amounts.mint-stack`, `amounts.burn`), each only where it
//! is used [T4, B7]. Against Manifold's real host bundle; without an engine it
//! fails (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_sema::Assets;

#[path = "review_driver_support/engine.rs"]
mod engine;

/// The engine functions a mod's module imports, as `module#name`.
fn imports(src: &str) -> Vec<String> {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(Assets::parse("item test:petal\n"));
    db.set_file("scripts/l.pta", src.to_string());
    db.set_uses(vec!["item.give".into()]);
    let built = db.build("m", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = built.linked.expect("it links");
    linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect()
}

#[test]
fn a_draw_a_mint_and_a_burn_link_onto_the_engine() {
    let got = imports(
        "component Lottery {
    var won = 0

    on use(player: Player) {
        won = random(in: 1..6)
        let prize = ItemStack.mint(@test:petal, count: won, reason: \"lottery\")
        prize.burn(\"no one wanted it\")
    }
}
",
    );
    for want in ["#random", "#mint-stack", "#burn"] {
        assert!(got.iter().any(|i| i.ends_with(want)), "{want} in {got:#?}");
    }
    assert!(
        got.iter().any(|i| i.contains("world-time") && i.ends_with("#random")),
        "{got:#?}"
    );
}

#[test]
fn a_mod_that_draws_and_mints_nothing_asks_nothing_new() {
    let got = imports(
        "component Counter {
    var clicks = 0

    on use(player: Player) {
        clicks += 1
    }
}
",
    );
    for not in ["#random", "#mint-stack", "#burn"] {
        assert!(!got.iter().any(|i| i.ends_with(not)), "{not} in {got:#?}");
    }
}
