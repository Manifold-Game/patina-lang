//! The scripts of the e2e test `e2e/manifold/tests/owner_hits.rs`, built here against
//! the engine's host bundle and the base library, read from that file so the two never
//! drift [owner-hits, 2026-12-05]: `entity.owner` read on things spawned as a player's
//! and as the mod's, and an exact hit (`entity.damage(…, region:)`) heard through
//! base-vitals' `Health` as `on health.hit`.
//!
//! Without an engine or a base checkout they fail (`review_driver_support`).

mod review_driver_support;

use std::collections::BTreeMap;

use review_driver_support::{Session, backend, base, base_closure, base_interfaces, read};

/// The text of the e2e file's `const name: &str = r#"…"#;`.
fn e2e_script(name: &str) -> String {
    let file = read("e2e/manifold/tests/owner_hits.rs");
    let start = format!("const {name}: &str = r#\"");
    let from = file
        .find(&start)
        .unwrap_or_else(|| panic!("the e2e test has no `{name}`"))
        + start.len();
    let len = file[from..].find("\"#;").expect("the script's end");
    file[from..from + len].to_string()
}

fn errors(s: &Session, b: &patina_db::Build) -> Vec<String> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| s.render(d))
        .collect()
}

#[test]
fn the_owner_script_builds() {
    let Some(backend) = backend() else { return };
    let mut assets = patina_sema::Assets::parse("prefab patina-owners:post\n");
    patina_manifold::assets::finish(&mut assets);
    let mut s = Session::new(&backend, "patina-owners", assets);
    let files = BTreeMap::from([("scripts/posts.pta".to_string(), e2e_script("POSTS"))]);
    let b = s.save(&files);
    assert_eq!(errors(&s, &b), Vec::<String>::new());
    assert!(b.linked.is_some(), "it links");
}

#[test]
fn the_exact_hit_script_builds_against_base_vitals() {
    let Some(backend) = backend() else { return };
    let packs = base_closure(&["base-vitals".to_string(), "base-humanoid".to_string()]);
    // The packs' data, and base-humanoid's profile's regions (`@base:head`), as the
    // driver reads a dependency's assets.
    let mut assets = patina_sema::Assets::default();
    for pack in &packs {
        let dir = base().join(pack).join("data");
        let Ok(kinds) = std::fs::read_dir(&dir) else {
            continue;
        };
        for kind in kinds.flatten() {
            for file in std::fs::read_dir(kind.path()).unwrap().flatten() {
                let rel = format!(
                    "data/{}/{}",
                    kind.file_name().to_string_lossy(),
                    file.file_name().to_string_lossy()
                );
                let text = std::fs::read_to_string(file.path()).unwrap();
                patina_manifold::assets::add_data_file(&mut assets, &rel, &text);
            }
        }
    }
    let profile = std::fs::read_to_string(
        base().join("base-humanoid/assets/base/skeleton_profiles/humanoid_v1.ron"),
    )
    .unwrap();
    patina_manifold::assets::add_hit_regions(&mut assets, &profile);
    patina_manifold::assets::finish(&mut assets);
    let mut s = Session::new(&backend, "patina-e2e-strikes", assets);
    s.db.set_interfaces(base_interfaces(&packs));
    let files = BTreeMap::from([("scripts/dummy.pta".to_string(), e2e_script("DUMMY"))]);
    let b = s.save(&files);
    assert_eq!(errors(&s, &b), Vec::<String>::new());
    let linked = b.linked.expect("it links");
    assert!(
        linked
            .pir
            .function("patina.host.entity.damage_at")
            .is_some(),
        "a damage given a region is an exact hit"
    );
}
