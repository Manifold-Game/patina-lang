//! `with` a trait (X3: "a trait is used wherever a component works: queries, `with`,
//! `entity.Freezable?`"; trait-remainders): a `pub` trait in an `if let`'s or a
//! handler parameter's `with` names the thing on the entity that offers it,
//! `e.Freezable`, found as `e.Freezable?` is, and the code runs only where there is
//! one. A function's parameter can't name one. Without an engine each test passes
//! without building.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use review_backend_support::*;

const WATCHED: &str = "pub trait Watched {
    fn poke() acts
    event changed()
}

pub component Vault: Watched {
    sync var pokes = 0

    fn poke() acts {
        pokes += 1
    }
}
";

fn build_with(backend: &Arc<Backend>, script: &str) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/vault.pta", WATCHED.to_string());
    db.set_file("scripts/poker.pta", script.to_string());
    db.build("game", &Default::default())
}

fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// The lowered function `name`.
fn pir(b: &Build, name: &str) -> String {
    let linked = b.linked.as_ref().expect("it links");
    let f = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no function `{name}`"));
    patina_ir::print::function(f)
}

#[test]
fn an_if_lets_with_names_a_trait_and_its_block_calls_through_it() {
    let Some(backend) = backend() else { return };
    let b = build_with(
        &backend,
        "component Poker {
    sync var poked = 0
    sync var not = 0

    on use(user: Entity) {
        if let e: Entity with Watched = entity {
            e.Watched.poke()
            poked += 1
        } else {
            not += 1
        }
    }
}
",
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let use_fn = pir(&b, "Poker.use");
    // Asked as `entity.Watched?` is: the engine's answer for the entity.
    assert!(use_fn.contains("patina.thing_on."), "{use_fn}");
}

#[test]
fn a_handlers_parameter_with_a_trait_runs_only_where_it_is_offered() {
    let Some(backend) = backend() else { return };
    let b = build_with(
        &backend,
        "component Poker {
    sync var poked = 0

    on use(user: Entity with Watched) {
        user.Watched.poke()
        poked += 1
    }
}
",
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let use_fn = pir(&b, "Poker.use");
    assert!(use_fn.contains("patina.thing_on."), "{use_fn}");
}

#[test]
fn a_functions_parameter_with_a_trait_is_p0210() {
    let Some(backend) = backend() else { return };
    let b = build_with(
        &backend,
        "component Poker {
    fn poke_it(e: Entity with Watched) {
        e.Watched.poke()
    }

    on use(user: Entity) {
        poke_it(user)
    }
}
",
    );
    let e = errors(&b);
    assert!(
        e.iter()
            .any(|(c, m)| *c == "P0210" && m.contains("`Watched` is a trait")),
        "{e:#?}"
    );
}

#[test]
fn a_name_that_is_neither_is_still_p0210() {
    let Some(backend) = backend() else { return };
    let b = build_with(
        &backend,
        "component Poker {
    on use(user: Entity) {
        if let e: Entity with Wached = entity {
            let x = 1
        }
    }
}
",
    );
    let e = errors(&b);
    assert!(e.iter().any(|(c, _)| *c == "P0210"), "{e:#?}");
}

/// A trait in a loop's filter [M8, X3; the owner's decision 3, 2026-12-04]: `for w:
/// Watched in entities` runs for the items that offer it, `w` the thing on each that
/// does, and `for e: Entity with Watched in …` the same with `e.Watched` the thing.
/// `if let w: Watched = e` binds the thing likewise. Each item is asked as
/// `e.Watched?` asks it.
#[test]
fn a_loops_filter_may_name_a_trait() {
    let Some(backend) = backend() else { return };
    let b = build_with(
        &backend,
        "component Poker {
    sync var looped = 0
    sync var filtered = 0
    sync var asked = 0
    var kept: [Entity] = []

    on use(user: Entity) {
        kept.add(user)
        for w: Watched in [user, entity] {
            looped += 1
            w.poke()
        }
        for e: Entity with Watched in kept {
            filtered += 1
            e.Watched.poke()
        }
        if let w: Watched = user {
            asked += 1
            w.poke()
        } else {
            asked -= 1
        }
    }
}
",
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let use_fn = pir(&b, "Poker.use");
    assert!(
        use_fn.matches("patina.thing_on.").count() >= 3,
        "each loop and the `if let` ask: {use_fn}"
    );
    // e2e/manifold/tests/crossmod.rs's
    // `a_loops_filter_runs_for_the_items_that_offer_its_trait`.
    let b = build_with(
        &backend,
        "component Poker {
    sync var looped = 0
    sync var filtered = 0
    sync var asked = 0

    on use(user: Entity) {
        for w: Watched in [user, entity] {
            looped += 1
            w.poke()
        }
        for e: Entity with Watched in [user] {
            filtered += 1
            e.Watched.poke()
        }
        if let w: Watched = user {
            asked += 1
        }
    }
}
",
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
}

/// What a trait in a loop's filter refuses: things of another trait (a block can't be
/// asked for another trait), and a trait over items that aren't entities.
#[test]
fn what_a_loops_trait_filter_refuses() {
    let Some(backend) = backend() else { return };
    let b = build_with(
        &backend,
        "pub trait Other {
    fn nudge() acts
}

component Poker {
    on use(user: Entity) {
        for w: Watched in world.all(Other) {
            let x = 1
        }
        for n: Watched in [1, 2] {
            let x = n
        }
    }
}
",
    );
    let e = errors(&b);
    assert_eq!(
        e,
        [
            (
                "P0906",
                "this loop's items are an Other, so its filter can't be a Watched".to_string()
            ),
            (
                "P0906",
                "this loop's items are an int, so its filter can't be a Watched".to_string()
            ),
        ],
        "{e:#?}"
    );
}
