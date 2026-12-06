//! TIER-2 A2: `player.limit("name")` names a limit in the engine's form,
//! `<namespace>.<thing>.max`: a mod.toml can declare no other, and the engine refuses
//! the whole mod at load for one, so the build says so at the call (P0442). Without
//! an engine each test passes without building.

mod review_sema_support;
use review_sema_support::{Out, assets, backend};

fn manifest(limit: &str) -> String {
    format!(
        "[package]\nid = \"game\"\n\n[[limits]]\nname = \"{limit}\"\ndefault = {{ player = 3, admin = 10 }}\nmax = 100\n"
    )
}

fn build(limit: &str, declared: &str) -> Option<Out> {
    let backend = backend()?;
    let manifest = manifest(declared);
    let mut db = patina_db::Db::new(backend);
    let mut known = assets();
    patina_manifold::assets::finish(&mut known);
    db.set_assets(known);
    db.set_uses(patina_manifold::package::uses_of_mod_toml(&manifest));
    db.set_manifest(Some(manifest));
    let src = format!(
        "component Cap {{\n    var most = 0\n    on every 1s {{\n        for p in world.players {{\n            most = p.limit(\"{limit}\") ?? 0\n        }}\n    }}\n}}\n"
    );
    db.set_file("scripts/p.pta", src);
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

fn codes(o: &Out) -> Vec<&'static str> {
    o.errors().into_iter().map(|e| e.code).collect()
}

#[test]
fn a_limit_is_named_as_the_engine_names_limits() {
    let Some(o) = build("game.parts.max", "game.parts.max") else {
        return;
    };
    assert_eq!(codes(&o), Vec::<&str>::new());
    // Declared, but in no form the engine loads: said at the call, with the name to use.
    for name in ["game.parts", "game.max", "game.parts.most"] {
        let Some(o) = build(name, name) else { return };
        assert_eq!(codes(&o), ["P0442"], "`{name}`");
        let words = o.errors()[0].message.clone();
        assert!(words.contains("<namespace>.<thing>.max"), "{words}");
    }
}
