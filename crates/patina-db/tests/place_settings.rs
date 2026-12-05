//! A place setting [A2; the owner's decision, 2026-12-05]: a `let` of a `Vec3`
//! whose default is written `Vec3(x: 1m, y: 2m, z: 0m)`, in the entity's frame.
//! Declared to the engine as a record of three distances in metres, its default
//! bytes the written-out place; read into the run when code reads it, the entity's
//! own bytes when it has a settings part. A gizmo's `handle.point` and
//! `handle.box` drag one (`gizmos_build.rs`). Run against a scripted host; fails
//! without an engine.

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
