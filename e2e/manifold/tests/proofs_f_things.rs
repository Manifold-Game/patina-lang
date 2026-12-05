//! Decided rules of things' first values, which only a running engine shows
//! (decision-proofs, unit r6/proofs-1), on the test mod `tests/mods/patina-proofs-f`
//! (`scripts/things.pta`):
//!
//! - `a_spawns_values_are_laid_over_the_prefabs`: `world.spawn(kind, at:, with:
//!   Bug(speed: 2.5))` of a prefab whose data gives `Bug` a lane of 3 and a hue of 4:
//!   the thing's `Bug` has the speed given and every other var as `Bug` declares it
//!   (lane 7, hue 5), over the prefab's.
//! - `a_part_named_beside_its_component_merges_into_it`: an archetype names `Gauge`
//!   once, by its key (its synced `level` and its server `hidden`), and its synced
//!   part beside it (`tint`): the thing carries all three.
//! - `a_var_no_part_has_is_the_engines_error_at_the_value`: an archetype writing a
//!   var `Gauge` lacks is refused by the engine, in words naming the var and listing
//!   the component's.

mod proofs_f_rig;
mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use proofs_f_rig::{MOD, PACK, rig};

#[test]
fn a_spawns_values_are_laid_over_the_prefabs() {
    let mut r = rig();
    let h = r.spawn("hatch", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, h, "hatch", "hatch", vec![], false).unwrap();
    let mut bugs = Vec::new();
    for _ in 0..40 {
        r.ticks(1);
        bugs = r.carrying("patina-proofs-f:bug--public");
        if !bugs.is_empty() {
            break;
        }
    }
    r.no_problems();
    assert_eq!(bugs.len(), 1, "one bug: {bugs:?}");
    let b = &bugs[0].1;
    let mut at = 0;
    let speed = support::f64_at(b, &mut at);
    let lane = support::int_at(b, &mut at);
    let hue = support::int_at(b, &mut at);
    assert_eq!(
        (speed, lane, hue),
        (2.5, 7, 5),
        "named as given, the rest as Bug declares them, over the prefab's 3 and 4"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_part_named_beside_its_component_merges_into_it() {
    let mut r = rig();
    let g = r.spawn("gauge", 1.0);
    r.ticks(2);
    assert_eq!(
        r.ints(g, "gauge--public"),
        [4, 2],
        "level from the component's entry, tint from its part's"
    );
    assert_eq!(r.ints(g, "gauge"), [5], "hidden from the component's entry");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_var_no_part_has_is_the_engines_error_at_the_value() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::copy_sources(MOD, &dir);
    support::write(
        &dir,
        "data/archetypes/gauge.ron",
        "Archetype(id: \"patina-proofs-f:gauge\", persistence: Saved,
    components: {
        \"manifold-sim:position\": (),
        \"patina-proofs-f:gauge\": (level: 4, nope: 1),
    })
",
    );
    let mut session = support::Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    support::player_pack(&pack, PACK, &[], true);
    let said = match ModTest::at(&dir).with_dev_mod(&pack).boot() {
        Err(e) => format!("{e:?} {e}"),
        Ok(booted) => match booted.serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        ) {
            Err(e) => format!("{e:?} {e}"),
            Ok(mut server) => {
                let n = support::notices(&mut server);
                let _ = server.shutdown();
                panic!("the archetype was taken: {n:#?}");
            }
        },
    };
    eprintln!("{said}");
    assert!(
        said.contains("has no var `nope`"),
        "the engine names the var: {said}"
    );
    assert!(
        said.contains("hidden") && said.contains("level") && said.contains("tint"),
        "and lists the component's: {said}"
    );
}
