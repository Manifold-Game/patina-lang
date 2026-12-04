//! B6, the owner's decision of 2026-12-04: an area comes from a zone's data file. A
//! zone is a placed thing whose archetype declares a trigger volume; `zone.area` is
//! the cells it holds where it stands, an `Area?` box the engine answers
//! (`entity.zone-of`), kept, compared, read and protected as any area. Its run is
//! the e2e's (`e2e/manifold/tests/zone_area.rs`). Against Manifold's real host
//! bundle; without an engine it fails (`review_driver_support/engine.rs`).

mod review_backend_support;

use review_backend_support::*;

const TRACK: &str = "component Track {
    var kept: Area? = none
    sync var cells = 0
    sync var wide = 0

    on every 1s {
        let area = entity.area ?? return
        if let was = kept {
            if was == area { return }
        }
        kept = area
        cells = area.cells.count
        match area.bounds {
            .box(from, to) => { wide = to.x - from.x + 1 }
            else => {}
        }
        if area.contains(entity.position.block) { wide += 100 }
    }
}
";

#[test]
fn a_zones_area_is_an_area_the_engine_answers() {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("track.pta", TRACK)]));
    let asks: Vec<&str> = l
        .pir
        .imports
        .iter()
        .filter(|i| i.name == "zone-of")
        .map(|i| i.module.as_str())
        .collect();
    assert_eq!(asks.len(), 1, "one import of `zone-of`: {asks:?}");
    assert!(asks[0].starts_with("manifold:entity/entity@"), "{asks:?}");
    assert!(
        l.pir
            .functions
            .iter()
            .any(|f| f.name == patina_manifold::zones::ZONE_AREA),
        "the glue reads it"
    );
}

#[test]
fn a_zones_area_is_protected_as_any_area() {
    let backend = backend().expect("an engine");
    let src = "component Track {
    var done = false

    on every 1s {
        if done { return }
        done = true
        world.protect(entity.area ?? return, unless: \"game.build\", reason: \"The track\")
    }
}
";
    let b = build(&backend, &[("track.pta", src)]);
    // The node is the mod's to declare (P0442): the area itself is accepted.
    let codes: Vec<&str> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert!(codes.iter().all(|c| *c == "P0442"), "{codes:?}");
}
