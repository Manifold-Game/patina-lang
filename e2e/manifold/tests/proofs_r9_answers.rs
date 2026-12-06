//! The owner's answers of 2026-12-05 the engine builds (unit r9/answers), end to end.
//!
//! - `an_optional_patch_of_a_dependency_outside_its_range_is_skipped` [R8-3]: a mod's
//!   optional dependency installed at a version its range doesn't take is skipped
//!   (X5), and so is the mod's `Patch(optional: true)` aimed at that dependency's
//!   entries, at the data stage, with a log line: the dependency's own data stands as
//!   it set it. Within its range the patch applies, after the dependency's own.

mod proofs_r7_c_rig;
mod support;

use proofs_r7_c_rig::{PLAYERS, a_mod, boot, build, players, serve};
use support::write;

const DEPENDENT: &str = "patina-r9-answers";
const PUMPS: &str = "patina-r9-answers-pumps";

/// The pumps' mod at `version`: a pump archetype whose rate its own update stage sets
/// to 2.
fn pumps_at(dir: &std::path::Path, version: &str) {
    a_mod(
        dir,
        PUMPS,
        version,
        "",
        "pub component Pump {\n    pub sync var rate = 1\n}\n",
        false,
    );
    write(
        dir,
        "data/archetypes/pump.ron",
        &format!(
            "Archetype(id: \"{PUMPS}:pump\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{PUMPS}:pump\": (rate: 1),
    }})
"
        ),
    );
    write(
        dir,
        "data/archetypes/pump.update.ron",
        &format!(
            "[
    Patch(target: \"{PUMPS}:pump\", ops: [
        Set(path: [\"components\", \"{PUMPS}:pump\", \"rate\"], value: 2),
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
