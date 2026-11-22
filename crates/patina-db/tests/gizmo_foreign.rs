//! A gizmo for another mod's component [E5; ladder-on-base C2]: a `pub component`'s
//! settings are on its surface, so a dependent's `gizmo for` it reads them and ties
//! its handles to them, keyed in the dependency's namespace, as base-logic's `Hinge`
//! and the ladder's 10 have it. Game code in a dependent still reads no setting of
//! another mod. Fails without an engine.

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

fn dependent(backend: &Arc<Backend>, file: &str, text: &str) -> patina_db::Build {
    let surface = door(backend);
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file(file, text.to_string());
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
fn a_pub_components_settings_are_on_its_surface() {
    let Some(backend) = backend() else { return };
    let surface = door(&backend);
    eprintln!("{}", surface.text);
    for setting in ["let pivot", "let open_angle", "let duration"] {
        assert!(
            surface.text.contains(setting),
            "{setting}: {}",
            surface.text
        );
    }
}

#[test]
fn a_gizmo_for_a_dependencys_component_builds_keyed_in_its_namespace() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "scripts/hinge_gizmo.pta",
        &read("examples/scripts/10-scatter-brush/hinge_gizmo.pta"),
    );
    assert_eq!(errors(&b), []);
    let linked = linked(b);
    let data: Vec<u8> = linked.pir.data.iter().flatten().copied().collect();
    let has = |needle: &[u8]| data.windows(needle.len()).any(|w| w == needle);
    assert!(
        has(b"doors:hinge--settings"),
        "the kernel names the dependency's settings part, in its namespace"
    );
    assert!(has(b"open_angle"), "and the setting its arc ties");
}

#[test]
fn game_code_reads_no_setting_of_another_mod() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "scripts/door.pta",
        "component Door {
    needs hinge: Hinge
    var seen = 0deg
    on use(user: Player) {
        seen = hinge.open_angle
    }
}
",
    );
    assert!(
        !errors(&b).is_empty(),
        "a setting of another mod isn't read by game code"
    );
}
