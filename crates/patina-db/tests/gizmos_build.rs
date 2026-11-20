//! Rung 18: gizmos [E5] (`specs/rung-18.md`). A `gizmo for` a component is editor
//! code: it never runs in the game [E1], so a mod's game code is the same with a
//! gizmo or without one.

mod review_sema_support;

use review_sema_support::*;

/// A built mod's component, shipped (without the two names sections).
fn shipped(files: &[(&str, &str)]) -> Vec<u8> {
    use wasmparser::{Parser, Payload};
    let o = build(files).expect("an engine");
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
    // The sections to leave out: the core module's `name` and the component's own
    // `component-name`, each as a range of the component's bytes.
    let mut cut: Vec<std::ops::Range<usize>> = Vec::new();
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if c.name() == "name" || c.name() == "component-name" => {
                cut.push(c.range())
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut at = 0;
    for r in cut {
        out.extend_from_slice(&linked.component[at..r.start]);
        at = r.end;
    }
    out.extend_from_slice(&linked.component[at..]);
    out
}

/// D1 [rung 18, stage 0]: a gizmo left out of the build took a frame in the game's
/// frame table. Its place among the mod's components moved the components after it
/// (the locked door's frame at offset 12, not 8), and every run of the door's
/// handlers saved and restored its frame and its part's record: 122 bytes shipped,
/// and 152 bytes copied where 96 were. Editor code now comes after the game's
/// components, and the game's frame table holds the game's alone.
#[test]
fn a_gizmo_leaves_the_games_code_as_it_was() {
    let hinge = read("examples/scripts/01-door/hinge.pta");
    let door = read("examples/scripts/01-door/locked_door.pta");
    let gizmo = read("examples/scripts/10-scatter-brush/hinge_gizmo.pta");
    let without = shipped(&[
        ("scripts/hinge.pta", &hinge),
        ("scripts/locked_door.pta", &door),
    ]);
    // The gizmo's file between the two, as in a mod folder sorted by name.
    let with = shipped(&[
        ("scripts/hinge.pta", &hinge),
        ("scripts/hinge_gizmo.pta", &gizmo),
        ("scripts/locked_door.pta", &door),
    ]);
    assert_eq!(
        with.len(),
        without.len(),
        "the game's code with the gizmo is the same size as without it"
    );
    assert!(with == without, "and the same bytes");
}
