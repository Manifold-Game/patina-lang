//! A search for another mod's component [ladder-on-base C3]: `world.all`,
//! `world.count` and `entity.nearby` take a dependency's `pub component` as what to
//! find, as they take the mod's own. The engine finds what carries it by its part,
//! keyed in the dependency's namespace (`doors:hinge`), whichever mod placed it; a
//! thing found is one a call to the dependency's functions may be made on (as the
//! tower defense's keeper finds what carries base-vitals' `Health`). Fails without an
//! engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use review_backend_support::*;

/// Script 1's hinge, `pub`: the dependency's component.
fn hinge() -> String {
    read("examples/scripts/01-door/hinge.pta").replacen("component Hinge", "pub component Hinge", 1)
}

fn door(backend: &Arc<Backend>) -> patina_sema::Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_namespace(Some("doors".to_string()));
    db.set_file("scripts/hinge.pta", hinge());
    let b = db.build("door-lib", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the hinge builds: {errors:#?}");
    db.interface("door-lib")
}

fn dependent(backend: &Arc<Backend>, text: &str) -> patina_db::Build {
    let surface = door(backend);
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_uses(vec!["entity.others".to_string()]);
    db.set_file("scripts/finder.pta", text.to_string());
    db.set_interfaces(vec![surface]);
    db.build(MOD, &Default::default())
}

fn errors(b: &patina_db::Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            (d.code, d.message.clone())
        })
        .collect()
}

#[test]
fn a_dependencys_component_is_searched_for_by_its_part() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "component Finder {
    sync var hinges = 0
    sync var near = 0
    on use(user: Player) {
        hinges = world.count(Hinge)
        near = entity.nearby(Hinge, within: 8m).count
        for door in world.all(Hinge) {
            if door.Hinge.open { hinges += 100 }
        }
    }
}
",
    );
    assert_eq!(errors(&b), []);
    let linked = linked(b);
    let data: Vec<u8> = linked.pir.data.iter().flatten().copied().collect();
    let has = |needle: &[u8]| data.windows(needle.len()).any(|w| w == needle);
    assert!(
        has(&patina_manifold::decls::type_id("doors:hinge").to_le_bytes()),
        "the search names the dependency's part, in its namespace"
    );
    assert!(
        !has(&patina_manifold::decls::type_id(&format!("{MOD}:hinge")).to_le_bytes()),
        "and not one of this mod's"
    );
}
