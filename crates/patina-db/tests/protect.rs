//! TIER-2 A7: `world.protect(area, unless: "node", reason:)` and
//! `world.unprotect(area)`, checked at build: the node is one the mod declares or
//! lists, as `player.may`'s is (P0442). Their run is the e2e's
//! (`e2e/manifold/tests/protect.rs`). Without an engine each test passes without
//! building.

mod review_sema_support;
use review_sema_support::{Out, assets, backend};

const DECLARES: &str = "[package]\nid = \"game\"\n\n[[permissions.declare]]\nname = \"game.build\"\ndefault = \"admin\"\n";
const USES: &str = "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"circuit.build\"]\n";
const NEITHER: &str = "[package]\nid = \"game\"\n\n[permissions]\nuses = []\n";

fn build(body: &str, manifest: &str) -> Option<Out> {
    let backend = backend()?;
    let mut db = patina_db::Db::new(backend);
    let mut known = assets();
    patina_manifold::assets::finish(&mut known);
    db.set_assets(known);
    db.set_uses(patina_manifold::package::uses_of_mod_toml(manifest));
    db.set_manifest(Some(manifest.to_string()));
    let src = format!(
        "component Guard {{\n    on every 1s {{\n        let here = entity.position.block\n        {body}\n    }}\n}}\n"
    );
    db.set_file("scripts/p.pta", src);
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

fn codes(o: &Out) -> Vec<&'static str> {
    o.errors().into_iter().map(|e| e.code).collect()
}

#[test]
fn an_area_is_protected_by_a_node_the_mod_knows() {
    for (body, manifest) in [
        (
            "world.protect(Area.sphere(here, radius: 3), unless: \"game.build\", reason: \"The track is the minions'\")",
            DECLARES,
        ),
        (
            "world.protect(Area.box(here, to: here.above), unless: \"circuit.build\", reason: \"Kept\")",
            USES,
        ),
        (
            "world.protect(Area.box(here, to: here), unless: \"game.build\", reason: \"Sealed\", until_restart: true)",
            DECLARES,
        ),
        (
            "world.unprotect(Area.column(here, radius: 1, height: 3))",
            NEITHER,
        ),
    ] {
        let Some(o) = build(body, manifest) else {
            return;
        };
        assert_eq!(codes(&o), Vec::<&str>::new(), "`{body}`");
    }
    // A node in neither would never pass: said at the call.
    let Some(o) = build(
        "world.protect(Area.box(here, to: here), unless: \"nobody.build\", reason: \"Kept\")",
        NEITHER,
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0442"]);
}
