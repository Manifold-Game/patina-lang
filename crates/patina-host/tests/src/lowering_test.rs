use super::*;

fn read(text: &str) -> Result<LoweringSurface, String> {
    LoweringSurface::from_json(&serde_json::from_str(text).expect("JSON"))
}

#[test]
fn a_lowering_section_reads_each_members_flags() {
    let l = read(
        r#"{
          "members": {
            "toy:spot.x": { "inline": { "axis": 0 } },
            "toy:spot.up": { "inline": { "step": [0, 1, 0] } },
            "toy:dir.north": { "inline": { "direction": [0, 0, -1] } },
            "toy:clock": { "inline": "nothing" },
            "toy:here": { "carrier": true },
            "toy:camera.move": { "sited": true },
            "toy:draw.line": { "anchors": [0, 1] },
            "toy:actor.socket": { "anchor": true },
            "toy:paint": { "job": "toy.paint.start" },
            "toy:unpaint": { "job": "toy.paint.undo", "receiver": true },
            "toy:dial.drag": { "setting_arg": "sets" }
          },
          "tool": { "value": "Tile", "index": "Stamp" }
        }"#,
    )
    .expect("a lowering section");
    assert_eq!(l.inline("toy:spot.x"), Some(Inline::Axis(0)));
    assert_eq!(l.inline("toy:spot.up"), Some(Inline::Step([0, 1, 0])));
    assert_eq!(
        l.inline("toy:dir.north"),
        Some(Inline::Direction([0, 0, -1]))
    );
    assert_eq!(l.inline("toy:clock"), Some(Inline::Nothing));
    assert_eq!(l.inline("toy:here"), None);
    assert!(l.member("toy:here").is_some_and(|m| m.carrier && !m.sited));
    assert!(l.member("toy:camera.move").is_some_and(|m| m.sited));
    assert_eq!(
        l.member("toy:draw.line").map(|m| m.anchors.clone()),
        Some(vec![0, 1])
    );
    assert!(l.member("toy:actor.socket").is_some_and(|m| m.anchor));
    let paint = l.member("toy:paint").expect("a job");
    assert_eq!(paint.job.as_deref(), Some("toy.paint.start"));
    assert!(!paint.job_receiver && l.member("toy:unpaint").is_some_and(|m| m.job_receiver));
    assert_eq!(
        l.member("toy:dial.drag")
            .and_then(|m| m.setting_arg.as_deref()),
        Some("sets")
    );
    assert_eq!(l.tool.value.as_deref(), Some("Tile"));
    assert_eq!(l.tool.index.as_deref(), Some("Stamp"));
    assert!(l.member("toy:anything.else").is_none());
}

#[test]
fn an_inline_member_names_a_computation_the_core_knows() {
    for bad in [
        r#"{ "members": { "t": { "inline": "teleport" } } }"#,
        r#"{ "members": { "t": { "inline": { "axis": 3 } } } }"#,
        r#"{ "members": { "t": { "inline": { "step": [1, 2] } } } }"#,
        r#"{ "members": { "t": { "inline": { "direction": [0, 2, 0] } } } }"#,
        r#"{ "members": { "t": { "anchors": ["first"] } } }"#,
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
    assert_eq!(read("{}").expect("empty"), LoweringSurface::default());
}
