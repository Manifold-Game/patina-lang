//! A place setting [A2; the owner's decision, 2026-12-05]: a `let` of a `Vec3`
//! whose default is written `Vec3(x: 1m, y: 2m, z: 0m)`, in the entity's frame.
//! Declared to the engine as a record of three distances in metres, its default
//! bytes the written-out place; read into the run when code reads it, the entity's
//! own bytes when it has a settings part. A gizmo's `handle.point` and
//! `handle.box` drag one (`gizmos_build.rs`). `entity.world_place(of:)` turns one by
//! the way the entity faces and moves it to the entity's feet [A2; r8/lang]. Run
//! against a scripted host; fails without an engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const SPAWNER: &str = "component Spawner {
    let spawn_at = Vec3(x: 1m, y: 2m, z: -3m)
    let area: Vec3 = Vec3(x: 4m, y: 0, z: 0.5m)
    var seen = 0

    on use(by) {
        seen = round(spawn_at.x / 1m) + round(spawn_at.y / 1m) * 10 + round(area.x / 1m) * 100
        if spawn_at.z == -3m && area.z == 0.5m && area.y == 0m { seen += 1000 }
    }
}
";

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

fn place(x: f64, y: f64, z: f64) -> Bytes {
    Bytes::default().float(x).float(y).float(z)
}

/// A field kind as text: `{x: F64, …}`.
fn kind(v: &Value) -> String {
    match v {
        Value::Variant(n, None) => n.clone(),
        Value::Variant(n, Some(inner)) if n == "Record" => {
            let fields: Vec<String> = items(inner)
                .iter()
                .map(|f| format!("{}: {}", text(at(f, "name")), kind(at(f, "kind"))))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Variant(n, Some(_)) => n.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_place_setting_is_declared_as_three_distances_with_its_written_default() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("spawner.pta", SPAWNER)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "spawner--settings");
    let kinds: Vec<(String, String)> = schema.iter().map(|(n, k)| (n.clone(), kind(k))).collect();
    let record = "{x: F64, y: F64, z: F64}";
    assert_eq!(
        kinds,
        [
            ("spawn_at".to_string(), record.to_string()),
            ("area".to_string(), record.to_string()),
        ]
    );
    let mut want = place(1.0, 2.0, -3.0).done();
    want.extend(place(4.0, 0.0, 0.5).done());
    assert_eq!(default_of(&decls, "spawner--settings"), want);
}

/// An entity with no settings part reads the declared places.
#[test]
fn a_place_setting_the_entity_lacks_reads_its_declared_default() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("spawner.pta", SPAWNER)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("spawner")), seen(0));
    let mut run = Run::new(&linked, h);
    run.dispatch("Spawner", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("spawner"))],
        seen(1 + 20 + 400 + 1000)
    );
}

/// An entity's own settings replace the declared ones: the place a designer set.
#[test]
fn a_place_setting_reads_what_the_entity_holds() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("spawner.pta", SPAWNER)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("spawner")), seen(0));
    let mut bytes = place(5.0, 6.0, 0.0).done();
    bytes.extend(place(7.0, 1.0, 0.5).done());
    h.parts.insert((4, part("spawner--settings")), bytes);
    let mut run = Run::new(&linked, h);
    run.dispatch("Spawner", "use", (4, 40), (5, 50)).unwrap();
    // spawn_at.z isn't -3 m and area.y isn't 0 m now.
    assert_eq!(run.host().parts[&(4, part("spawner"))], seen(5 + 60 + 700));
}

// ---- What is refused ------------------------------------------------------------------

fn errors_of(member: &str) -> Vec<(&'static str, String)> {
    let Some(backend) = backend() else {
        return vec![];
    };
    let src = format!("component Spawner {{\n    {member}\n}}\n");
    build(&backend, &[("spawner.pta", &src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn a_place_settings_default_writes_each_axis_as_a_distance() {
    if backend().is_none() {
        return;
    }
    // Every axis is written.
    assert_eq!(
        errors_of("let at = Vec3(x: 1m, y: 2m)"),
        [("P0433", "this `Vec3` needs its `z`".to_string())]
    );
    // Each says which axis it is.
    assert_eq!(
        errors_of("let at = Vec3(1m, 2m, 3m)")
            .iter()
            .map(|e| e.0)
            .collect::<Vec<_>>(),
        ["P0430", "P0430", "P0430"]
    );
    // An axis is x, y or z.
    assert_eq!(
        errors_of("let at = Vec3(x: 1m, y: 2m, w: 3m)")[0],
        ("P0431", "`Vec3` has no field `w`".to_string())
    );
    // Given once.
    assert_eq!(
        errors_of("let at = Vec3(x: 1m, x: 2m, y: 0m, z: 0m)")[0],
        ("P0432", "`x` is given twice".to_string())
    );
    // A distance, not a time.
    assert_eq!(
        errors_of("let at = Vec3(x: 1s, y: 0m, z: 0m)")[0],
        ("P0301", "`x` is a distance, and this is a time".to_string())
    );
    // A `Vec3` setting's default is a `Vec3` written out.
    assert_eq!(
        errors_of("let at: Vec3 = 3m")[0].0,
        "P0409",
        "{:?}",
        errors_of("let at: Vec3 = 3m")
    );
}

// ---- Where a place setting is in the world [A2; r8/lang] ------------------------------

const TURNED: &str = "component Spawner {
    let spawn_at = Vec3(x: 1m, y: 2m, z: -3m)
    var mm = [0, 0, 0]

    on use(by) {
        let p = entity.world_place(of: spawn_at)
        mm = [round(p.x / 1m * 1000.0), round(p.y / 1m * 1000.0), round(p.z / 1m * 1000.0)]
    }
}
";

/// Entity rows as `entity.read-entities` gives them: the handle, its lasting id, its
/// feet and its yaw in radians.
fn posed(handle: u64, id: u64, at: [f64; 3], yaw: f32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&handle.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    for c in at {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&yaw.to_le_bytes());
    out.extend_from_slice(&0f32.to_le_bytes());
    out
}

/// Where `TURNED`'s entity, standing at (10, 70, 20) and turned `yaw`, finds its
/// setting (1 m, 2 m, -3 m) in the world, in millimetres; and the fields each read
/// of the entity asked for.
fn turned(yaw: f32) -> (Vec<u8>, Vec<i32>) {
    use std::cell::RefCell;
    use std::rc::Rc;
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("spawner.pta", TURNED)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("spawner")), Bytes::default().uint(0).done());
    let asked: Rc<RefCell<Vec<i32>>> = Rc::default();
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/entity#read-entities", move |cx, args| {
        seen.borrow_mut().push(args[2].i32());
        let rp = args[3].i32() as u32;
        cx.list_at(rp, 0, 4, &posed(4, 40, [10.0, 70.0, 20.0], yaw));
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Spawner", "use", (4, 40), (5, 50)).unwrap();
    let mm = run.host().parts[&(4, part("spawner"))].clone();
    let fields = asked.borrow().clone();
    (mm, fields)
}

/// The list of three whole numbers `mm` holds.
fn mm(x: i64, y: i64, z: i64) -> Vec<u8> {
    Bytes::default().uint(3).int(x).int(y).int(z).done()
}

#[test]
fn a_place_setting_is_found_in_the_world_turned_by_the_entitys_facing() {
    let Some(_) = backend() else { return };
    assert_eq!(errors_of_src(TURNED), []);
    // Facing north (yaw 0): the entity's frame is the world's.
    let (mm_, fields) = turned(0.0);
    assert_eq!(mm_, mm(11_000, 72_000, 17_000));
    assert_eq!(fields, [1], "the entity's pose, once");
    // A quarter turn left, facing west: its x (east) points north and its z
    // (south) east, so (1, 2, -3) is 3 m west and 1 m north of its feet.
    let (mm_, _) = turned(std::f32::consts::FRAC_PI_2);
    assert_eq!(mm_, mm(7_000, 72_000, 19_000));
    // Facing south: x and z both reversed.
    let (mm_, _) = turned(std::f32::consts::PI);
    assert_eq!(mm_, mm(9_000, 72_000, 23_000));
}

fn errors_of_src(src: &str) -> Vec<(&'static str, String)> {
    let Some(backend) = backend() else {
        return vec![];
    };
    build(&backend, &[("spawner.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// It is server code's: the engine answers an entity's pose to the server's code
/// (client code reads where an entity is drawn, `entity.position`).
#[test]
fn finding_a_place_setting_in_the_world_is_server_codes() {
    if backend().is_none() {
        return;
    }
    let src = "component Spawner {
    let spawn_at = Vec3(x: 1m, y: 2m, z: -3m)
}

client component Look {
    needs spawner: Spawner
    var seen = 0.0

    on frame {
        seen = entity.world_place(of: spawner.spawn_at).y / 1m
    }
}
";
    let got = errors_of_src(src);
    eprintln!("{got:?}");
    assert_eq!(
        got.iter().map(|e| e.0).collect::<Vec<_>>(),
        ["P0858"],
        "{got:?}"
    );
}
