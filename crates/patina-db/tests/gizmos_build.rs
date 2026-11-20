//! Rung 18: gizmos [E5] (`specs/rung-18.md`). A `gizmo for` a component is editor
//! code compiled to a kernel the editor calls on the editing player's machine
//! (`patina_manifold::gizmos`): run here in the interpreter as a kernel instance
//! would call it, its request written and its reply read field by field. It never
//! runs in the game [E1], so a mod's game code is the same with a gizmo or without.
//! Fails without an engine.

mod brush_wire;
mod review_backend_support;

use brush_wire::{Answer, R, W, describe, invoke};
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const POINT: &str = "enki:gizmo";

fn hinge() -> String {
    read("examples/scripts/01-door/hinge.pta")
}

fn door() -> String {
    read("examples/scripts/01-door/locked_door.pta")
}

fn gizmo() -> String {
    read("examples/scripts/10-scatter-brush/hinge_gizmo.pta")
}

/// The hinge and its gizmo (script 1's hinge, and the ladder's gizmo for it).
fn hinge_and_gizmo() -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    Some(linked(build(
        &backend,
        &[("hinge.pta", &hinge()), ("hinge_gizmo.pta", &gizmo())],
    )))
}

/// The hinge's settings as the engine encodes them: `pivot` (a part's name),
/// `axis` (yaw), `open_angle` (radians), `duration` (seconds), `easing` (out) and
/// `sound` (an asset's dense id).
fn settings(open_angle: f64) -> Vec<u8> {
    W::default()
        .str("hinge")
        .uint(0)
        .raw(&open_angle.to_le_bytes())
        .raw(&0.4f64.to_le_bytes())
        .uint(2)
        .uint(0)
        .0
}

/// One row of a request.
struct Row {
    entity: u64,
    settings: Vec<u8>,
    poses: Vec<(&'static str, [f64; 3])>,
    selected: bool,
    drag: Option<(u64, f64)>,
}

fn request(rows: &[Row]) -> Vec<u8> {
    let mut w = W::default().uint(1).uint(0).uint(rows.len() as u64);
    for r in rows {
        w = w
            .uint(r.entity)
            .uint(r.settings.len() as u64)
            .raw(&r.settings);
        w = w.uint(r.poses.len() as u64);
        for (name, at) in &r.poses {
            w = w.str(name);
            for v in at {
                w = w.raw(&v.to_le_bytes());
            }
        }
        w = w.byte(u8::from(r.selected));
        w = match r.drag {
            Some((field, value)) => w.byte(1).uint(field).raw(&value.to_le_bytes()),
            None => w.byte(0),
        };
    }
    w.uint(0).0
}

/// A row of a reply, read.
#[derive(Debug, PartialEq)]
enum RowReply {
    Drawn {
        labels: Vec<(String, [f64; 3])>,
        arcs: Vec<Arc>,
    },
    Wants(Vec<String>),
    Fault(String),
}

#[derive(Debug)]
struct Arc {
    around: [f64; 3],
    axis: [f64; 3],
    from: f64,
    to: f64,
    radius: f64,
    tied: Option<(u64, f64)>,
}

fn f64_at(r: &mut R<'_>) -> f64 {
    let v = f64::from_le_bytes(r.0[r.1..r.1 + 8].try_into().unwrap());
    r.1 += 8;
    v
}

fn three(r: &mut R<'_>) -> [f64; 3] {
    [f64_at(r), f64_at(r), f64_at(r)]
}

fn read_rows(reply: &[u8]) -> Vec<(u64, RowReply)> {
    let mut r = R(reply, 0);
    assert_eq!((r.uint(), r.uint()), (1, 0), "version 1.0");
    let n = r.uint();
    let mut out = Vec::new();
    for _ in 0..n {
        let entity = r.uint();
        let row = match r.uint() {
            0 => {
                let labels = (0..r.uint()).map(|_| (r.str(), three(&mut r))).collect();
                let arcs = (0..r.uint())
                    .map(|_| {
                        assert_eq!(r.uint(), 0, "an arc");
                        let around = three(&mut r);
                        let axis = three(&mut r);
                        let (from, to, radius) = (f64_at(&mut r), f64_at(&mut r), f64_at(&mut r));
                        let tied = match r.0[r.1] {
                            0 => {
                                r.1 += 1;
                                None
                            }
                            _ => {
                                r.1 += 1;
                                let f = r.uint();
                                Some((f, f64_at(&mut r)))
                            }
                        };
                        Arc {
                            around,
                            axis,
                            from,
                            to,
                            radius,
                            tied,
                        }
                    })
                    .collect();
                RowReply::Drawn { labels, arcs }
            }
            1 => RowReply::Wants((0..r.uint()).map(|_| r.str()).collect()),
            2 => RowReply::Fault(r.str()),
            other => panic!("no row case {other}"),
        };
        out.push((entity, row));
    }
    assert_eq!(r.uint(), 0, "no extension");
    assert_eq!(r.1, reply.len(), "nothing after the reply");
    out
}

fn draw(linked: &patina_manifold::Linked, rows: &[Row]) -> Vec<(u64, RowReply)> {
    let mut run = Run::new(linked, Scripted::new());
    let answer = invoke(&mut run, POINT, "game:hinge", &request(rows));
    // It called nothing of the host: the editor's sandbox has nothing to answer.
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
    match answer {
        Answer::Reply(r) => read_rows(&r),
        other => panic!("a reply wanted: {other:?}"),
    }
}

fn deg(d: f64) -> f64 {
    d.to_radians()
}

/// Arcs are the same, their angles to a hair (`15deg` is worked out by the
/// compiler, `deg(15.0)` here).
impl PartialEq for Arc {
    fn eq(&self, o: &Arc) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
        let tied = match (self.tied, o.tied) {
            (Some((f, s)), Some((g, t))) => f == g && near(s, t),
            (None, None) => true,
            _ => false,
        };
        self.around == o.around
            && self.axis == o.axis
            && near(self.from, o.from)
            && near(self.to, o.to)
            && near(self.radius, o.radius)
            && tied
    }
}

/// The hinge's arc: about its part, around up, from 0 to `to`, a metre out, tied
/// to `open_angle` (field 2) snapping by 15°.
fn arc(at: [f64; 3], to: f64) -> Arc {
    Arc {
        around: at,
        axis: [0.0, 1.0, 0.0],
        from: 0.0,
        to,
        radius: 1.0,
        tied: Some((2, deg(15.0))),
    }
}

#[test]
fn the_hinges_gizmo_describes_the_setting_its_handle_ties() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let want = W::default()
        .uint(1)
        .uint(0) // version 1.0
        .uint(1) // one gizmo
        .str("game:hinge")
        .str("game:hinge--settings")
        .uint(1) // one field a handle ties
        .uint(2)
        .str("open_angle")
        .uint(0) // an angle, in radians
        .byte(0) // no range
        .byte(0) // no step
        .uint(0) // no extension
        .0;
    assert_eq!(describe(&mut run, POINT.as_bytes()), want);
    // Another point: nothing.
    assert!(describe(&mut run, b"enki:brush").is_empty());
    // Asked of another point, or another entry, `invoke` says so.
    assert_eq!(
        invoke(&mut run, "other:point", "game:hinge", &[]),
        Answer::Failed(0, String::new())
    );
    assert_eq!(
        invoke(&mut run, POINT, "game:door", &[]),
        Answer::Failed(1, String::new())
    );
}

#[test]
fn a_selected_hinge_shows_its_arc_and_its_angle() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let at = [1.0, 2.0, 3.0];
    let rows = draw(
        &linked,
        &[
            Row {
                entity: 7,
                settings: settings(deg(90.0)),
                poses: vec![("hinge", at)],
                selected: true,
                drag: None,
            },
            Row {
                entity: 8,
                settings: settings(deg(90.0)),
                poses: vec![("hinge", at)],
                selected: false,
                drag: None,
            },
        ],
    );
    assert_eq!(
        rows,
        vec![
            (
                7,
                RowReply::Drawn {
                    labels: vec![("90°".into(), [1.0, 2.0 + 1.2, 3.0])],
                    arcs: vec![arc(at, deg(90.0))],
                }
            ),
            // Not selected: the arc, and no label.
            (
                8,
                RowReply::Drawn {
                    labels: vec![],
                    arcs: vec![arc(at, deg(90.0))],
                }
            ),
        ]
    );
}

#[test]
fn a_dragged_handle_draws_at_its_value() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let at = [0.0, 0.0, 0.0];
    let rows = draw(
        &linked,
        &[Row {
            entity: 1,
            settings: settings(deg(90.0)),
            poses: vec![("hinge", at)],
            selected: true,
            drag: Some((2, deg(105.0))),
        }],
    );
    let RowReply::Drawn { labels, arcs } = &rows[0].1 else {
        panic!("{rows:?}")
    };
    assert_eq!(labels[0].0, "105°");
    assert!((arcs[0].to - deg(105.0)).abs() < 1e-12, "{arcs:?}");
}

#[test]
fn a_part_with_no_pose_is_asked_for() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let rows = draw(
        &linked,
        &[Row {
            entity: 3,
            settings: settings(deg(90.0)),
            poses: vec![("door", [0.0; 3])],
            selected: true,
            drag: None,
        }],
    );
    assert_eq!(rows, vec![(3, RowReply::Wants(vec!["hinge".into()]))]);
}

#[test]
fn settings_that_end_early_are_a_fault_of_that_row() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let mut short = settings(deg(90.0));
    short.truncate(6);
    let rows = draw(
        &linked,
        &[
            Row {
                entity: 4,
                settings: short,
                poses: vec![("hinge", [0.0; 3])],
                selected: true,
                drag: None,
            },
            Row {
                entity: 5,
                settings: settings(deg(30.0)),
                poses: vec![("hinge", [0.0; 3])],
                selected: true,
                drag: None,
            },
        ],
    );
    let RowReply::Fault(why) = &rows[0].1 else {
        panic!("{rows:?}")
    };
    assert!(why.contains("shorter"), "{why}");
    // The next row draws.
    assert!(matches!(&rows[1].1, RowReply::Drawn { labels, .. } if labels[0].0 == "30°"));
}

#[test]
fn a_fault_in_a_gizmos_code_says_its_line() {
    let Some(backend) = backend() else { return };
    let faulty = "gizmo for Hinge {
    on draw(selected: bool) {
        let n = if selected { 0 } else { 1 }
        let k = 10 % n
        draw.label(\"{k}\", at: pivot.position)
    }
}
";
    let linked = linked(build(
        &backend,
        &[("hinge.pta", &hinge()), ("faulty.pta", faulty)],
    ));
    let rows = draw(
        &linked,
        &[
            Row {
                entity: 1,
                settings: settings(deg(90.0)),
                poses: vec![("hinge", [0.0; 3])],
                selected: true,
                drag: None,
            },
            Row {
                entity: 2,
                settings: settings(deg(90.0)),
                poses: vec![("hinge", [0.0; 3])],
                selected: false,
                drag: None,
            },
        ],
    );
    let RowReply::Fault(why) = &rows[0].1 else {
        panic!("{rows:?}")
    };
    assert!(why.starts_with("scripts/faulty.pta:4: "), "{why}");
    assert!(matches!(&rows[1].1, RowReply::Drawn { labels, .. } if labels[0].0 == "0"));
}

/// D1 [rung 18, stage 0]: a gizmo left out of the build took a frame in the game's
/// frame table. Its place among the mod's components moved the components after it
/// (the locked door's frame at offset 12, not 8), and every run of the door's
/// handlers saved and restored its frame and its part's record: 122 bytes shipped,
/// and 152 bytes copied where 96 were. Editor code now comes after the game's
/// components, and the game's frame table holds the game's alone: every function of
/// the mod without the gizmo is the same with it, which adds only its kernel.
#[test]
fn a_gizmo_leaves_the_games_code_as_it_was() {
    let Some(backend) = backend() else { return };
    let (hinge, door, gizmo) = (hinge(), door(), gizmo());
    let without = linked(build(
        &backend,
        &[("hinge.pta", &hinge), ("locked_door.pta", &door)],
    ));
    // The gizmo's file between the two, as in a mod folder sorted by name.
    let with = linked(build(
        &backend,
        &[
            ("hinge.pta", &hinge),
            ("hinge_gizmo.pta", &gizmo),
            ("locked_door.pta", &door),
        ],
    ));
    // A function as printed, each piece of data it names by its bytes: the gizmo's
    // own words come before the glue's, so the data's numbers may move.
    fn printed(m: &patina_ir::Module, f: &patina_ir::Function) -> String {
        let text = patina_ir::print::function(f);
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("@data") {
            out.push_str(&rest[..at]);
            let digits: String = rest[at + 5..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let n: usize = digits.parse().unwrap();
            out.push_str(&format!("@data{:?}", m.data[n]));
            rest = &rest[at + 5 + digits.len()..];
        }
        out.push_str(rest);
        out
    }
    for f in &without.pir.functions {
        let other = with
            .pir
            .functions
            .iter()
            .find(|g| g.name == f.name)
            .unwrap_or_else(|| panic!("`{}` is gone with the gizmo", f.name));
        assert_eq!(
            printed(&with.pir, other),
            printed(&without.pir, f),
            "`{}` is the same with the gizmo",
            f.name
        );
    }
    let added: Vec<&str> = with
        .pir
        .functions
        .iter()
        .filter(|f| !without.pir.functions.iter().any(|g| g.name == f.name))
        .map(|f| f.name.as_str())
        .collect();
    assert!(
        added.iter().all(|n| n.starts_with("patina.gizmo.")
            || n.starts_with("gizmo for Hinge.")
            || n.starts_with("patina.export.ext_")
            || n.starts_with("patina.pc.")),
        "only the gizmo's kernel is added: {added:?}"
    );
}
