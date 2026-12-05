//! TIER-2 A5: the world's day, checked at build. Without an engine each test passes
//! without building.

mod review_sema_support;
use review_sema_support::{Out, assets, backend};

const ASKS: &str = "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"world.set-time\"]\n";
// A mod that isn't a game module: a game module holds `world.set-time` without asking.
const ASKS_NOT: &str =
    "[package]\nid = \"game\"\nkind = \"client-plugin\"\n\n[permissions]\nuses = []\n";

/// Build `body` in a component's `on every 1s` as the mod `game`, with `manifest` as
/// its `mod.toml`.
fn build(body: &str, manifest: &str) -> Option<Out> {
    let backend = backend()?;
    let mut db = patina_db::Db::new(backend);
    let mut known = assets();
    patina_manifold::assets::finish(&mut known);
    db.set_assets(known);
    db.set_uses(patina_manifold::package::uses_of_mod_toml(manifest));
    db.set_manifest(Some(manifest.to_string()));
    let src = format!(
        "component Days {{\n    var d = 0\n    on every 1s {{\n        {body}\n    }}\n}}\n"
    );
    db.set_file("scripts/p.pta", src);
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

fn codes(o: &Out) -> Vec<&'static str> {
    o.errors().into_iter().map(|e| e.code).collect()
}

#[test]
fn the_day_reads_and_a_named_time_of_day() {
    for ok in [
        "d = world.clock.day",
        "if world.clock.day_length > 10s { d = 1 }",
        "if world.clock.now > .dusk { d = 1 }",
        "world.clock.set(.noon)",
        "world.clock.set(20:30)",
    ] {
        let Some(o) = build(ok, ASKS) else { return };
        assert_eq!(codes(&o), Vec::<&str>::new(), "`{ok}`");
    }
    // `.noon` names a time of day only where one is wanted.
    let Some(o) = build("let t = .noon", ASKS) else {
        return;
    };
    assert_eq!(codes(&o), ["P0209"]);
    // Setting the time needs `world.set-time` in mod.toml, of a mod that isn't a game
    // module.
    let Some(o) = build("world.clock.set(.noon)", ASKS_NOT) else {
        return;
    };
    assert_eq!(codes(&o), ["P0445"]);
}
