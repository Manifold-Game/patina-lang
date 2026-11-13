//! Review findings about declarations, over small sources: starting values and
//! defaults (S4), against a test prelude shaped like a host's. No engine needed.

use patina_sema::{Assets, Const, Diagnostic, FileItems, HostPrelude, ItemCx, Ty, file_items};
use patina_syntax::{LineIndex, parse_file};

/// The file's items and every diagnostic of declaring it, as `(line, code, message)`.
fn items(src: &str) -> (FileItems, HostPrelude, Vec<(u32, &'static str, String)>) {
    let (mut p, diags) = patina_sema::prelude::read(
        "host event use(user: Entity) = \"Entity.interacted\"\n\
         host fn Player.tell(message: text) = \"Player.tell\"\n",
    );
    assert!(diags.is_empty(), "{diags:?}");
    let parse = parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let mut all: Vec<Diagnostic> =
        patina_sema::prelude::declare_types(&mut p, &[("scripts/t.pta", &parse.tree)])
            .into_iter()
            .map(|(_, d)| d)
            .collect();
    let assets = Assets::default();
    let items = file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src,
            amounts: &[],
        },
    );
    all.extend(items.diagnostics.clone());
    let ix = LineIndex::new(src);
    let seen = all
        .iter()
        .map(|d| (ix.line_col(d.range.start).line, d.code, d.message.clone()))
        .collect();
    (items, p, seen)
}

#[test]
fn s4_negative_starting_values_are_kept() {
    let (items, _, d) = items(
        "component T1 {
    var temp: float = -0.5
    var cold: time = -5s
    var neg: int = -3
    var low = -0.5
    var back = -90deg
    var least = -9223372036854775808
}
",
    );
    assert!(d.is_empty(), "{d:?}");
    let v = &items.components[0].vars;
    let got: Vec<(&str, Ty, &Const)> = v.iter().map(|v| (v.name.as_str(), v.ty, &v.init)).collect();
    assert_eq!(
        got,
        [
            ("temp", Ty::Float, &Const::float(-0.5)),
            ("cold", Ty::Time, &Const::float(-5.0)),
            ("neg", Ty::Int, &Const::Int(-3)),
            ("low", Ty::Float, &Const::float(-0.5)),
            (
                "back",
                Ty::Angle,
                &Const::float(-90.0 * std::f64::consts::PI / 180.0)
            ),
            ("least", Ty::Int, &Const::Int(i64::MIN)),
        ]
    );
}

#[test]
fn s4_a_whole_number_or_a_bare_zero_starts_a_float_or_a_quantity() {
    // Call G: as in a body, where `let x: float = 7` and `let t: time = 0` check.
    let (items, _, d) = items(
        "component N {
    var x: float = 1
    var t: time = 0
    var s: speed = 0
    let r: distance = 0
    let f: float = 3
}
",
    );
    assert!(d.is_empty(), "{d:?}");
    let c = &items.components[0];
    assert_eq!(c.vars[0].init, Const::float(1.0));
    assert_eq!(
        (c.vars[1].ty, &c.vars[1].init),
        (Ty::Time, &Const::float(0.0))
    );
    assert_eq!(
        (c.vars[2].ty, &c.vars[2].init),
        (Ty::Speed, &Const::float(0.0))
    );
    assert_eq!(
        (c.settings[0].ty, &c.settings[0].init),
        (Ty::Distance, &Const::float(0.0))
    );
    assert_eq!(
        (c.settings[1].ty, &c.settings[1].init),
        (Ty::Float, &Const::float(3.0))
    );
}

#[test]
fn s4_a_starting_value_of_the_wrong_type_is_one_error_at_the_value() {
    let (_, _, d) = items(
        "component N {
    var t: time = 5
    var n: int = 0.5
    var b: bool = -1
    let d: distance = 5s
}
",
    );
    let got: Vec<(u32, &str)> = d.iter().map(|x| (x.0, x.1)).collect();
    assert_eq!(
        got,
        [(2, "P0301"), (3, "P0301"), (4, "P0301"), (5, "P0301")],
        "{d:?}"
    );
    assert_eq!(d[0].2, "`t` is a time, but its starting value is an int");
    assert_eq!(d[3].2, "`d` is a distance, but its default is a time");
}

#[test]
fn s4_a_var_with_a_type_and_no_start_gets_that_type_s_start() {
    let (items, p, d) = items(
        "enum Phase { waiting, playing }
component N {
    var sp: speed
    var ph: Phase
    var maybe: Phase?
    var task: Task?
    var lit: bool
}
",
    );
    assert!(d.is_empty(), "{d:?}");
    let v = &items.components[0].vars;
    let Some(Ty::Enum(phase)) = p.ty("Phase") else {
        panic!()
    };
    assert_eq!(v[0].init, Const::float(0.0));
    assert_eq!(v[1].init, Const::Enum(phase, 0));
    assert_eq!(v[2].init, Const::None);
    assert_eq!(v[3].init, Const::None);
    assert_eq!(v[4].init, Const::Bool(false));
}

#[test]
fn s4_a_typed_var_may_start_with_a_bare_case() {
    let (items, p, d) = items(
        "enum Phase { waiting, playing }
component N {
    var phase: Phase = .playing
    var maybe: Phase? = .waiting
}
",
    );
    assert!(d.is_empty(), "{d:?}");
    let Some(Ty::Enum(phase)) = p.ty("Phase") else {
        panic!()
    };
    let v = &items.components[0].vars;
    assert_eq!(v[0].init, Const::Enum(phase, 1));
    assert_eq!(v[1].init, Const::Enum(phase, 0));
}

#[test]
fn s4_a_field_s_default_is_checked_where_it_is_written() {
    let (_, _, d) = items(
        "enum Phase { waiting, playing }
struct P {
    x: int = \"hello\"
    t: time = 5
    b: bool = 3
    far: distance = 5s
    kind: Phase = 7
    other: Phase = .nope
    sum: int = 1 + 1
}
component N { var n = 0 }
",
    );
    let got: Vec<(u32, &str)> = d.iter().map(|x| (x.0, x.1)).collect();
    assert_eq!(
        got,
        [
            (3, "P0301"),
            (4, "P0301"),
            (5, "P0301"),
            (6, "P0301"),
            (7, "P0301"),
            (8, "P0207"),
            (9, "P0409")
        ],
        "{d:?}"
    );
    assert_eq!(d[0].2, "`x` is an int, but its default is a string");
    assert_eq!(d[3].2, "`far` is a distance, but its default is a time");
}

#[test]
fn s4_a_field_s_default_may_be_negative_a_case_or_none() {
    let (_, p, d) = items(
        "enum Phase { waiting, playing }
struct Neg {
    x: int = -1
    cold: time = -5s
    ratio: float = 2
    wait: time = 0
    kind: Phase = .playing
    named: Phase = Phase.playing
    m: int? = 5
    gone: int? = none
}
component N { var n = 0 }
",
    );
    assert!(d.is_empty(), "{d:?}");
    let Some(Ty::Enum(phase)) = p.ty("Phase") else {
        panic!()
    };
    let s = p.strukt("Neg").unwrap();
    assert_eq!(
        s.defaults,
        [
            Some(Const::Int(-1)),
            Some(Const::float(-5.0)),
            Some(Const::float(2.0)),
            Some(Const::float(0.0)),
            Some(Const::Enum(phase, 1)),
            Some(Const::Enum(phase, 1)),
            Some(Const::Int(5)),
            Some(Const::None),
        ]
    );
}
