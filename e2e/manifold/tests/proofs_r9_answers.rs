//! The owner's answers of 2026-12-05 the engine builds (unit r9/answers), end to end.
//!
//! - `an_optional_patch_of_a_dependency_outside_its_range_is_skipped` [R8-3]: a mod's
//!   optional dependency installed at a version its range doesn't take is skipped
//!   (X5), and so is the mod's `Patch(optional: true)` aimed at that dependency's
//!   entries, at the data stage, with a log line: the dependency's own data stands as
//!   it set it. Within its range the patch applies, after the dependency's own.
//! - `a_required_patch_of_a_dependency_outside_its_range_is_a_load_error` [R9-2, round 10
//!   unit loads]: the same dependent's patch WITHOUT `optional: true` is a missing
//!   target when the dependency is skipped: the boot fails with the data stage's error
//!   naming the target, the dependency, the range taken and the version installed.
//!   Within its range it applies.

mod proofs_r7_c_rig;
mod support;

use proofs_r7_c_rig::{PLAYERS, a_mod, boot, build, players, serve};
use support::write;

const DEPENDENT: &str = "patina-r9-answers";
const PUMPS: &str = "patina-r9-answers-pumps";

/// The pumps' mod at `version`: a pump archetype whose rate its own update stage sets
/// to 2.
fn pumps_at(dir: &std::path::Path, version: &str) {
    pumps_of(dir, PUMPS, version);
}

/// [`pumps_at`], as mod `id`.
fn pumps_of(dir: &std::path::Path, id: &str, version: &str) {
    a_mod(
        dir,
        id,
        version,
        "",
        "pub component Pump {\n    pub sync var rate = 1\n}\n",
        false,
    );
    write(
        dir,
        "data/archetypes/pump.ron",
        &format!(
            "Archetype(id: \"{id}:pump\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{id}:pump\": (rate: 1),
    }})
"
        ),
    );
    write(
        dir,
        "data/archetypes/pump.update.ron",
        &format!(
            "[
    Patch(target: \"{id}:pump\", ops: [
        Set(path: [\"components\", \"{id}:pump\", \"rate\"], value: 2),
    ]),
]
"
        ),
    );
}

#[test]
fn an_optional_patch_of_a_dependency_outside_its_range_is_skipped() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let pumps = tmp.path().join(PUMPS);
    pumps_at(&pumps, "0.1.0");
    // The dependent: a data pack taking the pumps at `^0.1`, optionally, with an
    // optional patch setting the rate to 3.
    let dependent = tmp.path().join(DEPENDENT);
    a_mod(
        &dependent,
        DEPENDENT,
        "0.1.0",
        &format!("{PUMPS} = {{ version = \"^0.1\", optional = true }}\n"),
        "",
        false,
    );
    write(
        &dependent,
        "data/archetypes/pump.update.ron",
        &format!(
            "[
    Patch(target: \"{PUMPS}:pump\", optional: true, ops: [
        Set(path: [\"components\", \"{PUMPS}:pump\", \"rate\"], value: 3),
    ]),
]
"
        ),
    );
    build(&pumps, &[]);
    let players = players(tmp.path(), &[]);
    let rate = |label: &str| {
        let booted = boot(&[&dependent, &pumps], &players).expect(label);
        let mut w = serve(booted, None, PLAYERS);
        let pump = w.spawn(&format!("{PUMPS}:pump"), 1.0);
        let rate = w.ints(pump, &format!("{PUMPS}:pump--public"));
        w.no_problems();
        w.stop();
        rate
    };

    // Within its range: the dependent's optional patch lands after the pumps' own.
    assert_eq!(
        rate("the mods boot"),
        Some(vec![3]),
        "the dependent's optional patch applied at 0.1.0"
    );

    // The pumps' next major version, which the dependent's range doesn't take: the
    // pumps load on their own, and the patch aimed at their pump is skipped.
    pumps_at(&pumps, "0.2.0");
    build(&pumps, &[]);
    assert_eq!(
        rate("the mods boot with the pumps outside the range"),
        Some(vec![2]),
        "the pumps' own rate stands at 0.2.0: the optional patch was skipped"
    );
}

const R10_DEPENDENT: &str = "patina-r10-loads";
const R10_PUMPS: &str = "patina-r10-loads-pumps";

#[test]
fn a_required_patch_of_a_dependency_outside_its_range_is_a_load_error() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let pumps = tmp.path().join(R10_PUMPS);
    pumps_of(&pumps, R10_PUMPS, "0.1.0");
    // The dependent: a data pack taking the pumps at `^0.1`, optionally, with a patch
    // (not `optional: true`) setting the rate to 3.
    let dependent = tmp.path().join(R10_DEPENDENT);
    a_mod(
        &dependent,
        R10_DEPENDENT,
        "0.1.0",
        &format!("{R10_PUMPS} = {{ version = \"^0.1\", optional = true }}\n"),
        "",
        false,
    );
    write(
        &dependent,
        "data/archetypes/pump.update.ron",
        &format!(
            "[
    Patch(target: \"{R10_PUMPS}:pump\", ops: [
        Set(path: [\"components\", \"{R10_PUMPS}:pump\", \"rate\"], value: 3),
    ]),
]
"
        ),
    );
    build(&pumps, &[]);
    let players = players(tmp.path(), &[]);

    // Within its range: the dependent's patch lands after the pumps' own.
    let booted = boot(&[&dependent, &pumps], &players).expect("the mods boot");
    let mut w = serve(booted, None, PLAYERS);
    let pump = w.spawn(&format!("{R10_PUMPS}:pump"), 1.0);
    assert_eq!(
        w.ints(pump, &format!("{R10_PUMPS}:pump--public")),
        Some(vec![3]),
        "the dependent's patch applied at 0.1.0"
    );
    w.no_problems();
    w.stop();

    // The pumps' next major version, which the dependent's range doesn't take: the
    // pumps are skipped for the dependent, so its patch's target is missing and the
    // load fails, naming why.
    pumps_of(&pumps, R10_PUMPS, "0.2.0");
    build(&pumps, &[]);
    let error = match boot(&[&dependent, &pumps], &players) {
        Ok(_) => panic!("a required patch of a skipped dependency's entry fails the load"),
        Err(error) => error,
    };
    for part in [
        format!("patch target {R10_PUMPS}:pump is missing for mod '{R10_DEPENDENT}'"),
        format!("'{R10_PUMPS}'"),
        "outside the range".to_string(),
        "^0.1".to_string(),
        "0.2.0".to_string(),
        format!("{R10_DEPENDENT}:data/archetypes/pump.update.ron:2:"),
        "optional: true".to_string(),
    ] {
        assert!(
            error.contains(&part),
            "the load error names {part:?}: {error}"
        );
    }
}
