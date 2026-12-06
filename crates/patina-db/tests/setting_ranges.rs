//! Settings are options [E6] (rung 16, stage 2): a range as a setting's type gives
//! the inspector a slider with those ends, and `step` its notches. A whole-number
//! range holds whole numbers; the default sits inside the range and on a notch. The
//! ends and the step reach the engine in canonical units, which keeps every value
//! inside them. Fails without an engine.

mod review_sema_support;
use patina_host::Value;
use patina_manifold::ManifoldLinked;
use review_sema_support::{alone, backend};

const RANGES: &str = "component Gate {
    let density: 0.0..0.2 = 0.02         // trees per square metre: a slider
    let thickness: 1..8 = 3
    let size: 0..100 step 5 = 20
    let strength: 0.0..1.0 step 0.25 = 0.5
    let turn: 0deg..360deg step 15deg = 0deg
    let reach: 1m..30m = 4m
    let plain = 7
    var opened = 0

    on use(other) {
        opened += thickness + size
    }
}
";

/// Each setting of `Gate`'s settings part, by field, with its control.
fn controls(linked: &patina_manifold::Linked) -> Vec<Value> {
    let backend = backend().unwrap();
    let schemas = &backend.bundle.schemas;
    let decl = patina_host::value::decode(
        schemas,
        &schemas.payloads["mod-declarations"].shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode");
    let Some(Value::List(shared)) = decl.field("shared") else {
        panic!("no shared manifest: {decl:?}")
    };
    let Some(Value::List(components)) = shared[0].field("components") else {
        panic!("no components: {decl:?}")
    };
    let part = components
        .iter()
        .find(|c| c.field("local_id") == Some(&Value::str("gate--settings")))
        .expect("the settings part");
    let Some(Value::Option(Some(settings))) = part.field("settings") else {
        panic!("not a settings part: {part:?}")
    };
    let Some(Value::List(entries)) = settings.field("entries") else {
        panic!()
    };
    entries
        .iter()
        .map(|e| e.field("meta").unwrap().field("control").unwrap().clone())
        .collect()
}

/// A `Number` control's range and step, as numbers.
fn slider(control: &Value) -> (Option<(f64, f64)>, Option<f64>) {
    let Value::Variant(name, Some(fields)) = control else {
        panic!("not a number control: {control:?}")
    };
    assert_eq!(name, "Number");
    let f64_of = |v: &Value| match v {
        Value::F64(x) => *x,
        other => panic!("not an f64: {other:?}"),
    };
    let range = match fields.field("range") {
        Some(Value::Option(Some(r))) => Some((
            f64_of(r.field("lo").unwrap()),
            f64_of(r.field("hi").unwrap()),
        )),
        Some(Value::Option(None)) => None,
        other => panic!("range: {other:?}"),
    };
    let step = match fields.field("step") {
        Some(Value::Option(Some(s))) => Some(f64_of(s)),
        Some(Value::Option(None)) => None,
        other => panic!("step: {other:?}"),
    };
    (range, step)
}

#[test]
fn a_range_is_the_inspectors_slider_in_canonical_units() {
    let Some(o) = alone(RANGES) else { return };
    o.clean();
    let linked = o.build.linked.as_ref().unwrap();
    let got: Vec<_> = controls(linked).iter().map(slider).collect();
    let deg = std::f64::consts::PI / 180.0;
    assert_eq!(got.len(), 7);
    assert_eq!(got[0], (Some((0.0, 0.2)), None));
    assert_eq!(got[1], (Some((1.0, 8.0)), None));
    assert_eq!(got[2], (Some((0.0, 100.0)), Some(5.0)));
    assert_eq!(got[3], (Some((0.0, 1.0)), Some(0.25)));
    let (Some((lo, hi)), Some(step)) = got[4] else {
        panic!("{:?}", got[4])
    };
    assert_eq!(lo, 0.0);
    assert!((hi - 360.0 * deg).abs() < 1e-12 && (step - 15.0 * deg).abs() < 1e-12);
    assert_eq!(got[5], (Some((1.0, 30.0)), None));
    // A setting with no range type keeps none.
    assert_eq!(got[6], (None, None));
}

#[test]
fn a_whole_number_range_holds_whole_numbers() {
    let Some(o) = alone("component T {\n    let n: 1..8 = 3.5\n}\n") else {
        return;
    };
    assert_eq!(o.codes(), ["P0301"]);
}

#[test]
fn the_default_sits_on_a_step_with_the_nearest_as_fixes() {
    // The decided example [E6]: `22` isn't a step.
    let Some(o) = alone("component T {\n    let size: 0..100 step 5 = 22\n}\n") else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0939", 2, "22"));
    assert_eq!(e.message, "`22` isn't a step of `0..100 step 5`");
    assert!(e.help.contains("`20` and `25`"), "{}", e.help);
    assert_eq!(e.fix, "Use 20");
    assert!(o.fixed().contains("let size: 0..100 step 5 = 20"));

    let Some(o) = alone("component T {\n    let turn: 0deg..360deg step 15deg = 20deg\n}\n") else {
        return;
    };
    let e = o.only();
    assert_eq!(e.code, "P0939");
    assert!(e.help.contains("`15deg` and `30deg`"), "{}", e.help);

    let Some(o) = alone("component T {\n    let s: 0.0..1.0 step 0.25 = 0.3\n}\n") else {
        return;
    };
    assert!(o.only().help.contains("`0.25` and `0.5`"));

    // The range ends before the next notch: only the one below is offered.
    let Some(o) = alone("component T {\n    let s: 0..10 step 4 = 9\n}\n") else {
        return;
    };
    let e = o.only();
    assert!(e.help.contains("the nearest is `8`"), "{}", e.help);
}

#[test]
fn the_default_sits_inside_the_range() {
    let Some(o) = alone("component T {\n    let n: 1..8 = 9\n}\n") else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.token.as_str()), ("P0938", "9"));
    assert_eq!(e.message, "`n` starts at `9`, outside its range `1..8`");
}

#[test]
fn a_range_is_of_one_kind_of_number_low_end_first() {
    let Some(o) = alone("component T {\n    let d: 0..0.2 = 0.1\n}\n") else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.token.as_str()), ("P0935", "0"));
    assert_eq!(e.fix, "Write 0.0");
    assert!(o.fixed().contains("let d: 0.0..0.2 = 0.1"));

    let Some(o) = alone("component T {\n    let d: 0..360deg = 0deg\n}\n") else {
        return;
    };
    assert_eq!(o.only().code, "P0935");

    let Some(o) = alone("component T {\n    let d: 8..1 = 3\n}\n") else {
        return;
    };
    let e = o.only();
    assert_eq!(e.code, "P0936");
    assert!(o.fixed().contains("let d: 1..8 = 3"));

    let Some(o) = alone("component T {\n    let d: 0..10 step 0 = 0\n}\n") else {
        return;
    };
    assert_eq!(o.only().code, "P0937");

    let Some(o) = alone("component T {\n    let d: 0.0..1.0 step 1m = 0.0\n}\n") else {
        return;
    };
    assert_eq!(o.only().code, "P0935");

    let Some(o) = alone("component T {\n    let d: 1..true = 1\n}\n") else {
        return;
    };
    assert_eq!(o.only().code, "P0934");
}

#[test]
fn a_range_is_a_settings_type_only() {
    let Some(o) = alone("component T {\n    fn f(n: 1..8) -> int => n\n}\n") else {
        return;
    };
    assert!(o.codes().contains(&"P0933"), "{:?}", o.errors());
}
