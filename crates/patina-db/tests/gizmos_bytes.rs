//! Rung 18's bytes (`specs/rung-18.md`, section 4, stage 5): what a mod's gizmos add
//! to its shipped component (without its names). The first gizmo brings the kernel
//! (`describe`, `invoke`, the call's codec, its members); each further gizmo its own
//! code, its settings' codec and its row of `describe`. A mod's game code is the same
//! with a gizmo or without (`gizmos_build`). Printed as a table for the report, and
//! held to the gates ([`GATES`]). The compiler's output is the same whichever profile
//! the compiler is built at.

mod review_sema_support;

use review_sema_support::*;

/// A second component with an angle a gizmo ties, and its gizmo.
const WHEEL: &str = "component Wheel {
    let hub = entity.model.part(\"hub\")
    let spin = 45deg
}
";
const WHEEL_GIZMO: &str = "gizmo for Wheel {
    on draw(selected: bool) {
        handle.arc(around: hub.position, axis: .up, from: 0deg, to: spin, radius: 0.5m)
            .drag(sets: spin, snap: 5deg)
    }
}
";

/// A built mod's bytes: shipped (without the two names sections).
fn shipped(files: &[(&str, &str)]) -> i64 {
    use wasmparser::{Parser, Payload};
    let o = build(files).expect("an engine");
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    (linked.component.len() - names) as i64
}

/// The gates (measured + 10%, rounded down): each thing's first use and a further
/// one, in bytes of a shipped mod, at most. Beside each, what it measured when the
/// gates were asserted (engine bulk-5 `49143d361c`, batch D). A further gizmo is its
/// own settings' codec (the sandbox's, which leaves an asset's key alone), its call's
/// loop and its code. Batch D re-set them from rung 18's (3,799 / 1,202 and 3,461 on
/// `42525c6d6d`): on main the bare mod they are measured against is 186 bytes larger
/// (batch C's defects), and a gizmo's mod already held 79 of them, so a gizmo adds 79
/// bytes less (the mod with one is 107 bytes larger, 9,386).
///
/// Re-set 2026-12-05 after the owner-approved handle kinds (`handle.arrow`, gizmo wire
/// 1.1; `handle.point` and `handle.box`, wire 1.2) grew the editor's kernel: the first
/// use measured 4,119 (was 3,720) and beside a brush 3,781 (was 3,382); a further gizmo
/// is 1,191, smaller than before.
const GATES: &[(&str, i64, i64)] = &[
    // 4,119 / 1,191
    (
        "a gizmo (the kernel, the call's codec, its members; a further one)",
        4_530,
        1_310,
    ),
    // 3,781: the brushes' exports, shared
    ("a gizmo beside a brush", 4_159, 0),
];

#[test]
fn what_a_mods_gizmos_cost_in_bytes() {
    let hinge = read("examples/scripts/01-door/hinge.pta");
    let gizmo = read("examples/scripts/10-scatter-brush/hinge_gizmo.pta");
    let strata = read("examples/scripts/10-scatter-brush/strata.pta");
    let base = shipped(&[("scripts/hinge.pta", &hinge), ("scripts/wheel.pta", WHEEL)]);
    let one = shipped(&[
        ("scripts/hinge.pta", &hinge),
        ("scripts/hinge_gizmo.pta", &gizmo),
        ("scripts/wheel.pta", WHEEL),
    ]);
    let two = shipped(&[
        ("scripts/hinge.pta", &hinge),
        ("scripts/hinge_gizmo.pta", &gizmo),
        ("scripts/wheel.pta", WHEEL),
        ("scripts/wheel_gizmo.pta", WHEEL_GIZMO),
    ]);
    // Beside a brush: the kernel's exports are the brushes', shared.
    let brush = shipped(&[
        ("scripts/hinge.pta", &hinge),
        ("scripts/strata.pta", &strata),
        ("scripts/wheel.pta", WHEEL),
    ]);
    let both = shipped(&[
        ("scripts/hinge.pta", &hinge),
        ("scripts/hinge_gizmo.pta", &gizmo),
        ("scripts/strata.pta", &strata),
        ("scripts/wheel.pta", WHEEL),
    ]);
    let rows: Vec<(&str, i64, i64)> = vec![
        (
            "a gizmo (the kernel, the call's codec, its members; a further one)",
            one - base,
            two - one,
        ),
        ("a gizmo beside a brush", both - brush, 0),
    ];
    println!("| What | First use | A further use |");
    println!("|---|---|---|");
    for (what, first, further) in &rows {
        println!("| {what} | {first} | {further} |");
    }
    println!("the hinge and the wheel, no gizmo: {base}");
    for (what, first, further) in GATES {
        let (_, f, g) = rows.iter().find(|(w, ..)| w == what).expect("a row");
        assert!(f <= first, "{what}: first use {f} over its gate {first}");
        assert!(
            g <= further,
            "{what}: a further use {g} over its gate {further}"
        );
    }
}
