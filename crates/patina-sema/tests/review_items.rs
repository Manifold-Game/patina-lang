//! Review findings about declarations, over small sources: starting values and
//! defaults (S4), against a test prelude shaped like a host's. No engine needed.

use patina_sema::{Assets, Const, Diagnostic, FileItems, HostPrelude, ItemCx, Ty, file_items};
use patina_syntax::{LineIndex, parse_file};

/// Manifold's surface profile: the words the sources here are written in.
fn surface() -> patina_sema::surface::SurfaceProfile {
    patina_sema::surface::SurfaceProfile::parse(include_str!(
        "../../patina-manifold/prelude/surface.json"
    ))
    .expect("Manifold's surface profile reads")
}

/// The file's items and every diagnostic of declaring it, as `(line, code, message)`.
fn items(src: &str) -> (FileItems, HostPrelude, Vec<(u32, &'static str, String)>) {
    let (mut p, diags) = patina_sema::prelude::read(
        "host event use(user: Entity) = \"Entity.interacted\"\n\
         host fn Player.tell(message: text) = \"Player.tell\"\n",
        &surface(),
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
            file: "",
            dialect: patina_sema::dialect::data_only(),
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

/// The mod-level checks of `src`, as `(line, code, message)`, against a prelude with
/// a trait the host takes structs as.
fn mod_checks(src: &str) -> Vec<(u32, &'static str, String)> {
    let (mut p, diags) = patina_sema::prelude::read(
        "host event use(user: Entity) = \"Entity.interacted\"\n\
         host type Vec3: point\n\
         host type Sound: asset(sound)\n\
         enum Until { itself, released(sound: Sound), after(time: time) }\n\
         trait Motion { fn step(n: int) -> int }\n",
        &surface(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    let parse = parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let declared = patina_sema::prelude::declare_types(&mut p, &[("scripts/t.pta", &parse.tree)]);
    assert!(declared.is_empty(), "{declared:?}");
    let amounts = patina_sema::items::amounts_of(&parse.tree, p.words());
    let assets = Assets::default();
    let items = file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src,
            amounts: &amounts,
            file: "",
            dialect: patina_sema::dialect::data_only(),
        },
    );
    assert!(items.diagnostics.is_empty(), "{:?}", items.diagnostics);
    let amount_ranges: Vec<_> = items
        .amounts
        .iter()
        .map(|a| (a.name.clone(), a.name_range, "scripts/t.pta".to_string()))
        .collect();
    let ix = LineIndex::new(src);
    patina_sema::items::check_mod(&p, &items.components, &amount_ranges)
        .into_iter()
        .map(|(_, d)| (ix.line_col(d.range.start).line, d.code, d.message))
        .collect()
}

#[test]
fn p8_two_names_that_make_one_engine_key_are_an_error_at_the_second() {
    let d = mod_checks(
        "pub amount GoldCoin
pub amount Gold_coin
struct PullFast: Motion {
    n: int
    fn step(by: int) -> int { return by }
}
struct Pull_fast: Motion {
    n: int
    fn step(by: int) -> int { return by }
}
struct Plain { n: int }
struct Pla_in { n: int }
component Coin_purse { var a = 0 }
component CoinPurse { var b = 0 }
component Other { var c = 0 }
",
    );
    let got: Vec<(u32, &str)> = d.iter().map(|x| (x.0, x.1)).collect();
    assert_eq!(got, [(14, "P0415"), (7, "P0415"), (2, "P0415")], "{d:?}");
    assert_eq!(
        d[0].2,
        "`CoinPurse` and `Coin_purse` are one component to the engine: both are `coin_purse` there"
    );
    assert_eq!(
        d[1].2,
        "`Pull_fast` and `PullFast` are one struct to the engine: both are `pull_fast` there"
    );
}

#[test]
fn p5_a_struct_handed_to_the_host_holds_only_what_its_bytes_can_carry() {
    let d = mod_checks(
        "enum Mode { a, b }
struct Inner { far: distance }
struct Odd: Motion {
    label: text
    who: Entity
    name: string
    cue: Sound
    until: Until
    maybe: Entity?
    fn step(by: int) -> int { return by }
}
struct Fine: Motion {
    n: int
    ok: bool
    speed: speed
    mode: Mode
    target: Vec3? = none
    inner: Inner
    fn step(by: int) -> int { return by }
}
struct Free {
    label: text
    who: Entity
}
",
    );
    let got: Vec<(u32, &str)> = d.iter().map(|x| (x.0, x.1)).collect();
    assert_eq!(
        got,
        [
            (4, "P0427"),
            (5, "P0427"),
            (6, "P0427"),
            (7, "P0427"),
            (8, "P0427"),
            (9, "P0427")
        ],
        "{d:?}"
    );
    assert_eq!(
        d[0].2,
        "`label` is a text, and a `Motion` can't carry one: the engine keeps it as plain values"
    );
    assert_eq!(
        d[4].2,
        "`until` is an Until, which holds a Sound, and a `Motion` can't carry one: the engine keeps it as plain values"
    );
}

/// D53: a motion whose values could take more than the engine's 64 bytes built,
/// and its start failed at run time. Counted at the values' largest: a number
/// may take 10 bytes, a place 24, a float 8.
#[test]
fn d53_a_motion_past_the_engines_64_bytes_is_refused_at_its_name() {
    let d = mod_checks(
        "struct Far: Motion {
    a: Vec3
    b: Vec3
    c: Vec3
    fn step(by: int) -> int { return by }
}
struct Edge: Motion {
    a: Vec3
    b: Vec3
    s: speed
    t: time
    fn step(by: int) -> int { return by }
}
struct Plain {
    a: Vec3
    b: Vec3
    c: Vec3
}
",
    );
    let got: Vec<(u32, &str)> = d.iter().map(|x| (x.0, x.1)).collect();
    assert_eq!(got, [(1, "P0851")], "{d:?}");
    assert_eq!(
        d[0].2,
        "`Far`'s values can take up to 72 bytes, and the engine starts a motion of at most 64"
    );
}

#[test]
fn bk5_the_catalog_holds_every_kind_a_key_is() {
    // One kind per key: the last one read won, whichever order that was.
    let mut a = Assets::parse("item game:coin\nsound game:coin\nprefab game:crew\n");
    a.add("player_archetype", "game:crew");
    let mut b = Assets::default();
    b.add("player_archetype", "game:crew");
    b.extend(&Assets::parse(
        "sound game:coin\nprefab game:crew\nitem game:coin\n",
    ));
    assert_eq!(a, b, "the order things are read in changes nothing");
    assert_eq!(
        a.kinds_of("game:coin").collect::<Vec<_>>(),
        ["item", "sound"]
    );
    assert!(a.has("game:crew", "prefab") && a.has("game:crew", "player_archetype"));
    assert!(!a.has("game:coin", "tag"));
    assert_eq!(a.kinds_of("game:nope").count(), 0);
    assert_eq!(a.keys().collect::<Vec<_>>(), ["game:coin", "game:crew"]);
}

#[test]
fn bk5_a_key_that_is_two_kinds_is_the_one_its_type_says() {
    let (p, diags) = patina_sema::prelude::read(
        "host type Item: asset(item)\nhost type Sound: asset(sound)\n\
         host event use(user: Entity) = \"Entity.interacted\"\n",
        &surface(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    let src = "component Shop {
    let stock: Item = @game:coin
    let chime: Sound = @game:coin
    let key = @game:brass_key
    let which = @game:coin
}
";
    let parse = parse_file(src);
    let mut assets = Assets::parse("item game:coin\nsound game:coin\nitem game:brass_key\n");
    // The build's own notes about a key never stand in for what the key is.
    assets.add("player_archetype", "game:brass_key");
    let items = file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src,
            amounts: &[],
            file: "",
            dialect: patina_sema::dialect::data_only(),
        },
    );
    let s = &items.components[0].settings;
    let got: Vec<(&str, Ty)> = s.iter().map(|s| (s.name.as_str(), s.ty)).collect();
    assert_eq!(
        got,
        [
            ("stock", p.ty("Item").unwrap()),
            ("chime", p.ty("Sound").unwrap()),
            ("key", p.ty("Item").unwrap()),
            // Refused (below), and still declared so its uses say nothing more.
            ("which", Ty::Error)
        ]
    );
    let d = &items.diagnostics;
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].code, "P0604");
    assert_eq!(
        d[0].message,
        "`game:coin` is an item and a sound: say which is meant"
    );
}

#[test]
fn a_race_is_named_by_what_its_arms_wait_for() {
    // Every `wait first` was named `wait first`, so a race whose arms were edited
    // kept its name, and a call paused in it resumed into the wrong arm (W5; call C).
    use patina_sema::thir::{ExprKind, Stmt};
    use patina_sema::{BodySyntax, CheckCx, check_body};
    use patina_syntax::ast;
    let src = "component Drill {
    var done = false
    let patience = 3s
    fn hold() { wait 1s }
    fn run() {
        wait first {
            hold() => { done = true }
            patience => {}
            until done => {}
            1s  +  2s => {}
        }
    }
}
";
    let (mut items, p, d) = items(src);
    assert!(d.is_empty(), "{d:?}");
    patina_sema::items::mark_waits(&mut items.components);
    let parse = parse_file(src);
    let sf = ast::SourceFile::cast(&parse.tree).unwrap();
    let comp = patina_sema::surface::Words(&surface())
        .items(sf, patina_sema::surface::KindClass::Attached)
        .next()
        .unwrap();
    let members: Vec<_> = comp.members().collect();
    let (fi, f) = items.components[0].func("run").unwrap();
    let ast::Member::Fn(syntax) = members[f.member_index] else {
        panic!()
    };
    let assets = Assets::default();
    let checked = check_body(
        CheckCx {
            components: &items.components,
            prelude: &p,
            assets: &assets,
            amounts: &[],
            dialect: patina_sema::dialect::data_only(),
        },
        0,
        BodySyntax::Fn(fi, syntax),
    );
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let Stmt::Expr(e) = &checked.body.stmts[0] else {
        panic!()
    };
    let ExprKind::Wait(w) = &e.kind else { panic!() };
    assert_eq!(
        w.site,
        "wait first { Drill.hold() | patience | until done | 1s + 2s }"
    );
}
