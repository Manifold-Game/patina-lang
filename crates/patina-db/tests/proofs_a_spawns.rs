//! Decided rules of "Entities, players and teams" (docs/decisions.md) about a spawn's
//! first values, built through every stage against Manifold's real host bundle. Fails
//! without an engine.
//!
//! - `with:` names the mod's own server components only: a dependency's component or
//!   a client component is P0332;
//! - a list whose components have more than 64 parts between them is refused when the
//!   mod is built, as the engine takes at most 64 starting values a spawn.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use review_backend_support::*;

fn codes(b: &Build) -> Vec<&'static str> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect()
}

const BELTS: &str = "pub component Conveyor {
    pub var speed = 2
}
";

/// `with:` gives the mod's own server components their first values: a dependency's
/// component and a client component are not its to set (P0332), as the engine sets a
/// mod's own components only [TIER-2 D6; decided under the owner's delegation,
/// 2026-12-04].
#[test]
fn a_dependencys_or_client_component_is_no_with() {
    let backend = backend().expect("an engine");
    // The provider `belts`, built for its surface.
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/belts.pta", BELTS.to_string());
    let b = db.build("belts", &Default::default());
    assert!(
        codes(&b).is_empty(),
        "the provider builds: {:?}",
        b.diagnostics
    );
    let belts = db.interface("belts");

    let dependent = |with: &str| {
        let src = format!(
            "component Bug {{
    var speed = 1.0
}}

client component Look {{
    var near = 0
}}

component Nest {{
    on every 5s {{
        world.spawn(@game:goblin, at: entity.position, {with})
    }}
}}
"
        );
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file("scripts/game.pta", src);
        db.set_interfaces(vec![belts.clone()]);
        db.build("game", &Default::default())
    };
    // The mod's own server component: built.
    let b = dependent("with: Bug(speed: 2.0)");
    assert!(codes(&b).is_empty(), "{:#?}", b.diagnostics);
    for with in [
        "with: Conveyor(speed: 3)",
        "with: Look(near: 1)",
        "with: [Bug(speed: 2.0), Conveyor(speed: 3)]",
        "with: [Look(), Bug()]",
    ] {
        assert_eq!(codes(&dependent(with)), ["P0332"], "`{with}`");
    }
}

/// `n` components, each one var (one part), all given to one spawn.
fn spawn_of(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n {
        src.push_str(&format!("component C{i} {{\n    var n = 0\n}}\n\n"));
    }
    let list: Vec<String> = (0..n).map(|i| format!("C{i}(n: {i})")).collect();
    src.push_str(&format!(
        "component Nest {{
    on every 5s {{
        world.spawn(@game:goblin, at: entity.position, with: [{}])
    }}
}}
",
        list.join(", ")
    ));
    src
}

/// A spawn starts at most 64 parts of components (the engine's `SpawnWith` takes at
/// most 64 starting values, one a part): 64 build, and 65 are refused when the mod is
/// built, in words [the owner's decision, 2026-12-04; how it is built].
#[test]
fn a_list_of_more_than_64_parts_is_refused_at_build() {
    let backend = backend().expect("an engine");
    linked(build(&backend, &[("nest.pta", &spawn_of(64))]));
    let b = build(&backend, &[("nest.pta", &spawn_of(65))]);
    assert!(b.linked.is_none(), "not built");
    let said: Vec<String> = b.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert!(
        said.iter()
            .any(|m| m.contains("65 parts") && m.contains("at most 64")),
        "{said:#?}"
    );
}
