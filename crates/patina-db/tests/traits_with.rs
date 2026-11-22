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
