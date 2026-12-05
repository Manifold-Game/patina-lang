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
        arcs: Vec<Handle>,
    },
    Wants(Vec<String>),
    Fault(String),
}

/// A handle drawn: an arc (case 0), an arrow (case 1, since 1.1), a point (case 2,
/// since 1.2) or a box (case 3, since 1.2).
#[derive(Debug, PartialEq)]
enum Handle {
    Arc(Arc),
    Arrow(Arrow),
    Point {
        at: [f64; 3],
        tied: Option<(u64, f64)>,
    },
    Box {
        at: [f64; 3],
        size: [f64; 3],
        tied: Option<(u64, f64)>,
    },
}

/// An arrow: where it starts, its direction, its length, and its tie.
#[derive(Debug)]
struct Arrow {
    from: [f64; 3],
    along: [f64; 3],
    length: f64,
    tied: Option<(u64, f64)>,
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
    assert_eq!((r.uint(), r.uint()), (1, 2), "version 1.2");
    let n = r.uint();
    let mut out = Vec::new();
    for _ in 0..n {
        let entity = r.uint();
        let row = match r.uint() {
            0 => {
                let labels = (0..r.uint()).map(|_| (r.str(), three(&mut r))).collect();
                let arcs = (0..r.uint())
                    .map(|_| {
                        let case = r.uint();
                        let at = three(&mut r);
                        let way = if case == 2 { [0.0; 3] } else { three(&mut r) };
                        let numbers: Vec<f64> = match case {
                            0 => (0..3).map(|_| f64_at(&mut r)).collect(),
                            1 => vec![f64_at(&mut r)],
                            2 | 3 => vec![],
                            other => panic!("no handle case {other}"),
                        };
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
                        match case {
                            0 => Handle::Arc(Arc {
                                around: at,
                                axis: way,
                                from: numbers[0],
                                to: numbers[1],
                                radius: numbers[2],
                                tied,
                            }),
                            1 => Handle::Arrow(Arrow {
                                from: at,
                                along: way,
                                length: numbers[0],
                                tied,
                            }),
                            2 => Handle::Point { at, tied },
                            _ => Handle::Box {
                                at,
                                size: way,
                                tied,
                            },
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
    draw_on(&mut run, "game:hinge", rows)
}

/// One call of gizmo `id` on `run`'s instance, as the editor makes each editor tick.
fn draw_on(run: &mut Run<'_>, id: &str, rows: &[Row]) -> Vec<(u64, RowReply)> {
    let answer = invoke(run, POINT, id, &request(rows));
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

/// Two ties are the same, their snaps to a hair.
fn same_tie(a: Option<(u64, f64)>, b: Option<(u64, f64)>) -> bool {
    match (a, b) {
        (Some((f, s)), Some((g, t))) => f == g && (s - t).abs() < 1e-12,
        (None, None) => true,
        _ => false,
    }
}

impl PartialEq for Arrow {
    fn eq(&self, o: &Arrow) -> bool {
        self.from == o.from
            && self.along == o.along
            && (self.length - o.length).abs() < 1e-12
            && same_tie(self.tied, o.tied)
    }
}

/// Arcs are the same, their angles to a hair (`15deg` is worked out by the
/// compiler, `deg(15.0)` here).
impl PartialEq for Arc {
    fn eq(&self, o: &Arc) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
        let tied = same_tie(self.tied, o.tied);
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
fn arc(at: [f64; 3], to: f64) -> Handle {
    Handle::Arc(Arc {
        around: at,
        axis: [0.0, 1.0, 0.0],
        from: 0.0,
        to,
        radius: 1.0,
        tied: Some((2, deg(15.0))),
    })
}

#[test]
fn the_hinges_gizmo_describes_the_setting_its_handle_ties() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let want = W::default()
        .uint(1)
        .uint(2) // version 1.2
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
    assert!(
        matches!(&arcs[0], Handle::Arc(a) if (a.to - deg(105.0)).abs() < 1e-12),
        "{arcs:?}"
    );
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

/// A lamp whose light reaches a distance down from its bulb, and its gizmo: an arrow
/// from the bulb, down, as long as `reach`, which dragging its tip sets [E5;
/// r6/editor]. `reach` is a slider from 1 m to 10 m in half metres.
const LAMP: &str = "component Lamp {
    let bulb = entity.model.part(\"bulb\")
    let reach: 1m..10m step 0.5m = 4m
    let brightness = 1.0
}
";
const LAMP_GIZMO: &str = "gizmo for Lamp {
    on draw(selected: bool) {
        let at = bulb.position
        handle.arrow(from: at, along: .down, length: reach).drag(sets: reach, snap: 0)
        if selected {
            draw.label(\"lamp\", at: at + 0.5m * .up)
        }
    }
}
";

fn lamp() -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    Some(linked(build(
        &backend,
        &[("lamp.pta", LAMP), ("lamp_gizmo.pta", LAMP_GIZMO)],
    )))
}

/// The lamp's settings as the engine encodes them: `bulb` (a part's name), `reach`
/// (metres) and `brightness`.
fn lamp_settings(reach: f64) -> Vec<u8> {
    W::default()
        .str("bulb")
        .raw(&reach.to_le_bytes())
        .raw(&1.0f64.to_le_bytes())
        .0
}

fn lamp_row(entity: u64, reach: f64, at: [f64; 3], drag: Option<f64>) -> Row {
    Row {
        entity,
        settings: lamp_settings(reach),
        poses: vec![("bulb", at)],
        selected: false,
        drag: drag.map(|v| (1, v)),
    }
}

/// The lamp's arrow: from the bulb, down, `length` long, tied to `reach` (field 1)
/// with a snap of 0 (the setting's step).
fn arrow(at: [f64; 3], length: f64) -> Handle {
    Handle::Arrow(Arrow {
        from: at,
        along: [0.0, -1.0, 0.0],
        length,
        tied: Some((1, 0.0)),
    })
}

#[test]
fn an_arrow_ties_a_distance_and_says_its_range_and_step() {
    let Some(linked) = lamp() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    let want = W::default()
        .uint(1)
        .uint(2) // version 1.2
        .uint(1) // one gizmo
        .str("game:lamp")
        .str("game:lamp--settings")
        .uint(1) // one field a handle ties
        .uint(1)
        .str("reach")
        .uint(1) // a distance, in metres
        .byte(1) // its range
        .raw(&1.0f64.to_le_bytes())
        .raw(&10.0f64.to_le_bytes())
        .byte(1) // its step
        .raw(&0.5f64.to_le_bytes())
        .uint(0) // no extension
        .0;
    assert_eq!(describe(&mut run, POINT.as_bytes()), want);
}

#[test]
fn an_arrow_is_drawn_from_its_place_along_its_direction_as_long_as_its_setting() {
    let Some(linked) = lamp() else { return };
    let at = [2.0, 5.0, -1.0];
    let mut run = Run::new(&linked, Scripted::new());
    let mut selected = lamp_row(4, 4.0, at, None);
    selected.selected = true;
    let rows = draw_on(
        &mut run,
        "game:lamp",
        &[selected, lamp_row(5, 2.5, at, None)],
    );
    assert_eq!(
        rows,
        vec![
            (
                4,
                RowReply::Drawn {
                    labels: vec![("lamp".into(), [2.0, 5.5, -1.0])],
                    arcs: vec![arrow(at, 4.0)],
                }
            ),
            (
                5,
                RowReply::Drawn {
                    labels: vec![],
                    arcs: vec![arrow(at, 2.5)],
                }
            ),
        ]
    );
}

/// A gizmo with an arc and an arrow answers both, in the order it drew them, each
/// with its own case and its own setting.
#[test]
fn a_gizmo_draws_arcs_and_arrows_in_its_order() {
    let Some(backend) = backend() else { return };
    let crane = "component Crane {
    let mast = entity.model.part(\"mast\")
    let swing = 120deg
    let boom = 6m
}
";
    let gizmo = "gizmo for Crane {
    on draw(selected: bool) {
        let at = mast.position
        handle.arrow(from: at, along: .north, length: boom).drag(sets: boom, snap: 1m)
        handle.arc(around: at, axis: .up, from: 0deg, to: swing, radius: boom)
            .drag(sets: swing, snap: 15deg)
    }
}
";
    let linked = linked(build(
        &backend,
        &[("crane.pta", crane), ("crane_gizmo.pta", gizmo)],
    ));
    let mut run = Run::new(&linked, Scripted::new());
    let settings = W::default()
        .str("mast")
        .raw(&deg(120.0).to_le_bytes())
        .raw(&6.0f64.to_le_bytes())
        .0;
    let rows = draw_on(
        &mut run,
        "game:crane",
        &[Row {
            entity: 9,
            settings,
            poses: vec![("mast", [0.0, 10.0, 0.0])],
            selected: false,
            drag: Some((2, 7.5)),
        }],
    );
    // The boom dragged to 7.5 m: the arrow's length and the arc's radius follow it.
    assert_eq!(
        rows,
        vec![(
            9,
            RowReply::Drawn {
                labels: vec![],
                arcs: vec![
                    Handle::Arrow(Arrow {
                        from: [0.0, 10.0, 0.0],
                        along: [0.0, 0.0, -1.0],
                        length: 7.5,
                        tied: Some((2, 1.0)),
                    }),
                    Handle::Arc(Arc {
                        around: [0.0, 10.0, 0.0],
                        axis: [0.0, 1.0, 0.0],
                        from: 0.0,
                        to: deg(120.0),
                        radius: 7.5,
                        tied: Some((1, deg(15.0))),
                    }),
                ],
            }
        )]
    );
}

/// An arc's angles are in the entity's frame [the owner, 2026-11-20]: the kernel
/// answers them as the code wrote them, wherever the entity stands, and the request
/// carries no facing for it to fold in. The editor turns the arc by the entity's
/// facing about its axis (that editor isn't built: nothing hosts the kernel yet).
#[test]
fn an_arcs_angles_are_the_entitys_wherever_it_stands() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    // The same hinge placed three ways: the part's place moves; its angles don't.
    let places = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 3.0, -7.0]];
    let rows: Vec<Row> = places
        .iter()
        .enumerate()
        .map(|(i, at)| Row {
            entity: i as u64,
            settings: settings(deg(90.0)),
            poses: vec![("hinge", *at)],
            selected: false,
            drag: None,
        })
        .collect();
    let drawn = draw(&linked, &rows);
    for (i, at) in places.iter().enumerate() {
        assert_eq!(
            drawn[i],
            (
                i as u64,
                RowReply::Drawn {
                    labels: vec![],
                    arcs: vec![arc(*at, deg(90.0))],
                }
            )
        );
    }
}

/// A gizmo draws each editor tick [the owner, 2026-11-20]: each call of the kernel is
/// one drawing of its rows, from the rows alone. Called again on the same instance
/// with a drag's new value it draws at that value; called without the drag it draws
/// at the stored setting: nothing of a call is kept for the next. When the editor
/// calls it, and that the game sees a drag on release, are the editor's (not built).
#[test]
fn each_call_draws_its_rows_alone_so_the_editor_calls_it_each_tick() {
    let Some(linked) = hinge_and_gizmo() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let row = |drag: Option<f64>| Row {
        entity: 1,
        settings: settings(deg(90.0)),
        poses: vec![("hinge", [0.0; 3])],
        selected: true,
        drag: drag.map(|v| (2, v)),
    };
    let label = |rows: &[(u64, RowReply)]| match &rows[0].1 {
        RowReply::Drawn { labels, .. } => labels[0].0.clone(),
        other => panic!("{other:?}"),
    };
    // Three ticks of a drag, then the tick after it ends.
    for (drag, want) in [
        (Some(deg(95.0)), "95°"),
        (Some(deg(100.0)), "100°"),
        (Some(deg(120.0)), "120°"),
        (None, "90°"),
    ] {
        let rows = draw_on(&mut run, "game:hinge", &[row(drag)]);
        assert_eq!(label(&rows), want);
    }
    // The lamp's arrow too: its length follows the drag, then the setting.
    let Some(lamp) = lamp() else { return };
    let mut run = Run::new(&lamp, Scripted::new());
    for (drag, want) in [(Some(6.5), 6.5), (None, 4.0)] {
        let rows = draw_on(&mut run, "game:lamp", &[lamp_row(2, 4.0, [0.0; 3], drag)]);
        assert_eq!(
            rows,
            vec![(
                2,
                RowReply::Drawn {
                    labels: vec![],
                    arcs: vec![arrow([0.0; 3], want)],
                }
            )]
        );
    }
}

// ---- A point and a box [A2; the owner's decision, 2026-12-05] -------------------------

const SPAWNER: &str = "component Spawner {
    let spawn_at = Vec3(x: 1m, y: 2m, z: -3m)
    let area = Vec3(x: 4m, y: 2m, z: 4m)
}
";

const SPAWNER_GIZMO: &str = "gizmo for Spawner {
    on draw(selected: bool) {
        handle.point(at: spawn_at).drag(sets: spawn_at, snap: 0.5m)
        handle.box(at: spawn_at, size: area).drag(sets: area, snap: 1m)
        if selected {
            draw.label(\"spawn\", at: spawn_at + 1m * .up)
        }
    }
}
";

fn spawner() -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    Some(linked(build(
        &backend,
        &[
            ("spawner.pta", SPAWNER),
            ("spawner_gizmo.pta", SPAWNER_GIZMO),
        ],
    )))
}

/// The spawner's settings as the engine encodes them: `spawn_at` and `area`, three
/// `f64`s each (metres).
fn spawner_settings(at: [f64; 3], area: [f64; 3]) -> Vec<u8> {
    let mut w = W::default();
    for v in at.iter().chain(&area) {
        w = w.raw(&v.to_le_bytes());
    }
    w.0
}

/// A request of one row, its drag (if any) a place's three numbers.
fn place_request(
    entity: u64,
    settings: Vec<u8>,
    selected: bool,
    drag: Option<(u64, [f64; 3])>,
) -> Vec<u8> {
    let mut w = W::default()
        .uint(1)
        .uint(2)
        .uint(1)
        .uint(entity)
        .uint(settings.len() as u64)
        .raw(&settings)
        .uint(0)
        .byte(u8::from(selected));
    w = match drag {
        Some((field, v)) => {
            let mut w = w.byte(1).uint(field);
            for x in v {
                w = w.raw(&x.to_le_bytes());
            }
            w
        }
        None => w.byte(0),
    };
    w.uint(0).0
}

fn draw_place(linked: &patina_manifold::Linked, request: &[u8]) -> Vec<(u64, RowReply)> {
    let mut run = Run::new(linked, Scripted::new());
    let answer = invoke(&mut run, POINT, "game:spawner", request);
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
    match answer {
        Answer::Reply(r) => read_rows(&r),
        other => panic!("a reply wanted: {other:?}"),
    }
}

#[test]
fn a_place_setting_a_handle_ties_is_described_as_a_place() {
    let Some(linked) = spawner() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    let want = W::default()
        .uint(1)
        .uint(2) // version 1.2
        .uint(1) // one gizmo
        .str("game:spawner")
        .str("game:spawner--settings")
        .uint(2) // two fields handles tie
        .uint(0)
        .str("spawn_at")
        .uint(3) // a place: three distances, in the entity's frame
        .byte(0) // no range
        .byte(0) // no step
        .uint(1)
        .str("area")
        .uint(3)
        .byte(0)
        .byte(0)
        .uint(0) // no extension
        .0;
    assert_eq!(describe(&mut run, POINT.as_bytes()), want);
}

#[test]
fn a_point_and_a_box_are_drawn_at_their_settings_in_the_entitys_frame() {
    let Some(linked) = spawner() else { return };
    let settings = spawner_settings([1.0, 2.0, -3.0], [4.0, 2.0, 4.0]);
    let rows = draw_place(&linked, &place_request(6, settings, true, None));
    assert_eq!(
        rows,
        vec![(
            6,
            RowReply::Drawn {
                labels: vec![("spawn".into(), [1.0, 3.0, -3.0])],
                arcs: vec![
                    Handle::Point {
                        at: [1.0, 2.0, -3.0],
                        tied: Some((0, 0.5)),
                    },
                    Handle::Box {
                        at: [1.0, 2.0, -3.0],
                        size: [4.0, 2.0, 4.0],
                        tied: Some((1, 1.0)),
                    },
                ],
            }
        )]
    );
}

/// A dragged place is three numbers in the request: the point, and the box centred
/// on it, follow the drag; a dragged size changes only the box.
#[test]
fn a_dragged_point_or_box_draws_at_its_value() {
    let Some(linked) = spawner() else { return };
    let settings = spawner_settings([1.0, 2.0, -3.0], [4.0, 2.0, 4.0]);
    let moved = draw_place(
        &linked,
        &place_request(6, settings.clone(), false, Some((0, [0.0, 0.5, 8.0]))),
    );
    assert_eq!(
        moved,
        vec![(
            6,
            RowReply::Drawn {
                labels: vec![],
                arcs: vec![
                    Handle::Point {
                        at: [0.0, 0.5, 8.0],
                        tied: Some((0, 0.5)),
                    },
                    Handle::Box {
                        at: [0.0, 0.5, 8.0],
                        size: [4.0, 2.0, 4.0],
                        tied: Some((1, 1.0)),
                    },
                ],
            }
        )]
    );
    let sized = draw_place(
        &linked,
        &place_request(6, settings, false, Some((1, [6.0, 1.0, 2.0]))),
    );
    assert_eq!(
        sized,
        vec![(
            6,
            RowReply::Drawn {
                labels: vec![],
                arcs: vec![
                    Handle::Point {
                        at: [1.0, 2.0, -3.0],
                        tied: Some((0, 0.5)),
                    },
                    Handle::Box {
                        at: [1.0, 2.0, -3.0],
                        size: [6.0, 1.0, 2.0],
                        tied: Some((1, 1.0)),
                    },
                ],
            }
        )]
    );
}
