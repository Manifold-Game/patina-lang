//! lang-core-1: the five decided core features, compiled. Each mod is built from
//! strings through every stage against Manifold's real host bundle and its linked
//! module run on a scripted host (`patina_interp::scripted`). Fails without an
//! engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

// ---- 1. `match` in full (C18) -----------------------------------------------------

const MATCHES: &str = "enum Speed { slow, fast }
enum Inner { inner(x: int, y: int), empty }
enum Move {
    go(speed: Speed, steps: int)
    wrap(inside: Inner, tag: string)
    stop
}

component Matches {
    var out = 0

    fn make(n: int) -> Move {
        if n == 0 { return .go(.fast, steps: 3) }
        if n == 1 { return .wrap(.inner(4, y: 5), tag: \"a\") }
        return .stop
    }

    fn walk(n: int) -> int => match make(n) {
        .go(.fast, 3) => 1
        .go(_, steps) where steps > 5 => 2
        .go(_, _) => 3
        .wrap(.inner(x, 5), \"a\") => 10 + x
        .wrap(_, _) => 4
        .stop => 5
    }

    fn word(n: int) -> int => match n {
        0 => 100
        -1 => 200
        big where big > 9 => big
        else => 0
    }

    fn flag(b: bool) -> int => match b {
        true => 1000
        false => 2000
    }

    on use(other) {
        out = walk(0) + walk(1) + walk(2) + word(0) + word(-1) + word(40) + word(3) + flag(out == 0)
    }
}
";

#[test]
fn a_match_in_full_runs_compiled() {
    let Some(_) = backend() else { return };
    // 1 + 14 + 5 + 100 + 200 + 40 + 0 + 1000
    assert_eq!(used(MATCHES, "Matches", "matches", seen(0)), seen(1360));
}

// ---- 2. struct fields with defaults (A4) ------------------------------------------

/// The element defaults part `local` declares: each collection var's name and its
/// records' starting bytes.
fn element_defaults(decls: &patina_host::Value, local: &str) -> Vec<(String, Vec<u8>)> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return items(at(c, "element_defaults"))
                    .iter()
                    .map(|e| {
                        let bytes = match at(e, "value") {
                            patina_host::Value::Bytes(b) => b.clone(),
                            patina_host::Value::List(l) => {
                                l.iter().map(|x| uint(x) as u8).collect()
                            }
                            other => panic!("bytes wanted: {other:?}"),
                        };
                        (text(at(e, "path")).to_string(), bytes)
                    })
                    .collect();
            }
        }
    }
    panic!("no part `{local}` declared");
}

const OFFERS: &str = "enum Kind { plain, rare }
struct Spot {
    x: float = 1.5
    y: float
}
struct Offer {
    price: int
    featured: bool = true
    tries: int = -3
    kind: Kind = .rare
    at: Spot
}
struct Bare {
    n: int
}

component Shop {
    var offers: [int: Offer] = [:]
    var spot: Spot? = none
    var bare: [int: Bare] = [:]
    var plain: [int: int] = [:]
    var count = 0

    on use(other) {
        count += 1
    }
}
";

/// A struct's written defaults reach the engine as the starting record of every
/// map and optional var that holds one, so a field added to such a record starts
/// at its default after a reload or an older save, not at its kind's zero. A
/// collection whose records have no default declares none.
#[test]
fn struct_defaults_are_the_records_element_defaults() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("shop.pta", OFFERS)]));
    let decls = declared(&backend, &linked);
    let got = element_defaults(&decls, "shop");
    let spot = Bytes::default().float(1.5).float(0.0).done();
    // `{ key: 0, value: Offer { price: 0, featured: true, tries: -3, kind: .rare,
    // at: Spot { x: 1.5, y: 0 } } }`.
    let mut offer = Bytes::default()
        .int(0)
        .int(0)
        .byte(1)
        .int(-3)
        .uint(1)
        .done();
    offer.extend(&spot);
    assert_eq!(
        got,
        [("offers".to_string(), offer), ("spot".to_string(), spot)],
        "only the vars whose records hold a default"
    );
}

// ---- 3. ranges (T4) and closures --------------------------------------------------

const RANGES: &str = "component Ranges {
    var out = 0
    var limit = 4

    fn small(x: int) -> bool => x < limit

    on use(other) {
        for i in 0 until 10 step 3 { out += i }
        for i in 5 down_to 1 { out += 100 * i }
        let r = -2..2
        for i in r { out += 10000 }
        if 7 in 0..10 step 7 { out += 1000000 }
        if 1.5s in 1s until 2s { out += 10000000 }
        var xs: [int] = []
        for i in 0 until 6 { xs.add(i) }
        let low = x => x < limit
        out += 100000000 * (xs.count(low) + xs.count(small))
    }
}
";

#[test]
fn ranges_and_kept_closures_run_compiled() {
    let Some(_) = backend() else { return };
    // 0+3+6+9, 100*(5+4+3+2+1), 5 * 10000, 7 in, 1.5s in, (4 + 4) * 10^8.
    let want = 18 + 1500 + 50000 + 1000000 + 10000000 + 800000000;
    let start = Bytes::default().int(0).int(4).done();
    let after = Bytes::default().int(want).int(4).done();
    assert_eq!(used(RANGES, "Ranges", "ranges", start), after);
}

// ---- 4. a parameter of any number of values (C12) ---------------------------------

const VARIADIC: &str = "component Sums {
    var out = 0

    fn sum(values: ..int) -> int {
        var total = 0
        for v in values { total += v }
        return total
    }

    fn scaled(by: int, values: ..int) -> int => by * sum(values.count, 1)

    on use(other) {
        out = sum(1, 2, 3, 4) + 100 * sum() + 1000 * scaled(2, 7, 7, 7) + 100000 * min(5, 3, 8)
    }
}
";

#[test]
fn values_given_bare_run_compiled() {
    let Some(_) = backend() else { return };
    // 10, 0, 2 * (3 + 1), 3.
    assert_eq!(
        used(VARIADIC, "Sums", "sums", seen(0)),
        seen(10 + 8000 + 300000)
    );
}

// ---- 5. optional component vars of any type (dec:226-234) -------------------------

const KEEP: &str = "component Keep {
    var best: int? = none
    var stamp: Moment? = none
    var name: string? = \"first\"
    var label: text? = none
    var ratio: float? = 0.5
    var wait_for: time? = none
    var flag: bool? = none
    var uses = 0

    on use(other) {
        uses += 1
        if let b = best { best = b + 1 } else { best = 10 }
        if let n = name { name = none } else { name = \"again\" }
        label = \"hi\"
        if let r = ratio { ratio = r * 2.0 }
        if let f = flag { flag = !f } else { flag = true }
        if let w = wait_for { wait_for = none } else { wait_for = 2s }
    }
}
";

fn some(inner: Vec<u8>) -> Vec<u8> {
    let mut v = vec![1];
    v.extend(inner);
    v
}

/// An optional var of a plain type, text or a moment is the engine's `Option` of
/// its kind: declared so, started as written, and read back as a run left it.
#[test]
fn optional_vars_of_any_type_are_saved_and_read_back() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("keep.pta", KEEP)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "keep");
    let kinds: Vec<(String, String)> = schema
        .iter()
        .map(|(n, k)| {
            let inner = match k {
                patina_host::Value::Variant(name, Some(inner)) if name == "Option" => {
                    match &**inner {
                        patina_host::Value::Variant(n, _) => format!("Option({n})"),
                        other => format!("Option({other:?})"),
                    }
                }
                patina_host::Value::Variant(name, _) => name.clone(),
                other => format!("{other:?}"),
            };
            (n.clone(), inner)
        })
        .collect();
    let want: Vec<(String, String)> = [
        ("best", "Option(I64)"),
        ("stamp", "Option(I64)"),
        ("name", "Option(String)"),
        // Text is the engine's message, a list of its bytes [C11; screens-text-1].
        ("label", "Option(List)"),
        ("ratio", "Option(F64)"),
        ("wait_for", "Option(F64)"),
        ("flag", "Option(Bool)"),
        ("uses", "I64"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(kinds, want);
    let text = |s: &str| Bytes::default().text(s).done();
    // `"hi"` as text: its message, the literal's key and no arguments.
    let hi = String::from_utf8(patina_ir::text::head(
        &patina_ir::text::Template::words("hi").key("game.text"),
        0,
    ))
    .unwrap();
    let f64b = |x: f64| x.to_le_bytes().to_vec();
    let fresh = default_of(&decls, "keep");
    let mut want = vec![0, 0];
    want.extend(some(text("first")));
    want.push(0);
    want.extend(some(f64b(0.5)));
    want.extend([0, 0, 0]);
    assert_eq!(fresh, want, "the declared default");
    let mut h = Scripted::new();
    h.parts.insert((4, part("keep")), fresh);
    let mut run = Run::new(&linked, h);
    run.dispatch("Keep", "use", (4, 40), (5, 50)).unwrap();
    let mut once = some(Bytes::default().int(10).done());
    once.push(0);
    once.push(0);
    once.extend(some(text(&hi)));
    once.extend(some(f64b(1.0)));
    once.extend(some(f64b(2.0)));
    once.extend([1, 1]);
    once.extend(Bytes::default().int(1).done());
    assert_eq!(run.host().parts[&(4, part("keep"))], once, "after one use");
    run.dispatch("Keep", "use", (4, 40), (5, 50)).unwrap();
    let mut twice = some(Bytes::default().int(11).done());
    twice.push(0);
    twice.extend(some(text("again")));
    twice.extend(some(text(&hi)));
    twice.extend(some(f64b(2.0)));
    twice.push(0);
    twice.extend([1, 0]);
    twice.extend(Bytes::default().int(2).done());
    assert_eq!(run.host().parts[&(4, part("keep"))], twice, "after two");
}

const OWNER: &str = "component Owner {
    var who: Player? = none
    var team: Team? = none
    sync var best: int? = none

    on use(player: Player) {
        who = player
        best = 3
    }
}
";

/// A player that may be missing is the engine's `Option` of a player's id, with
/// the player role at its path; a placed thing that may be missing is its id, 0
/// for none; a synced one travels in the public part.
#[test]
fn optional_players_and_placed_things_are_declared() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("owner.pta", OWNER)]));
    let decls = declared(&backend, &linked);
    let kind = |local: &str, name: &str| {
        let s = schema_of(&decls, local);
        format!("{:?}", s.iter().find(|(n, _)| n == name).unwrap().1)
    };
    assert!(
        kind("owner", "who").starts_with("Variant(\"Option\", Some(Variant(\"Record\""),
        "{}",
        kind("owner", "who")
    );
    assert_eq!(kind("owner", "team"), "Variant(\"I64\", None)");
    assert!(
        kind("owner--public", "best").contains("Option"),
        "{}",
        kind("owner--public", "best")
    );
    assert_eq!(default_of(&decls, "owner"), [0, 0], "who none, team 0");
    assert_eq!(default_of(&decls, "owner--public"), [0], "best none");
}

/// A release after one with optional vars: the shape ledger keeps plain types
/// only, as it did for an optional enum or record, so `upgrade(old)` can't read an
/// optional var's older copy and says so; the release builds without the upgrade.
#[test]
fn an_upgrade_cant_read_an_optional_vars_older_copy() {
    let Some(backend) = backend() else { return };
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/keep.pta",
        "component Keep {\n    var best: int? = none\n    var name: string? = none\n    on use(other) { best = 1 }\n}\n".into(),
    );
    let first = db.build(MOD, &Default::default());
    assert!(!first.has_errors(), "{:?}", first.diagnostics);
    db.set_file(
        "scripts/keep.pta",
        "component Keep {\n    var best: int? = none\n    var name: string? = none\n    var total = 0\n    upgrade(old) {\n        if let b = old.best { total = b }\n    }\n    on use(other) { best = 1 }\n}\n".into(),
    );
    let second = db.build(MOD, &first.ledger);
    let errors: Vec<_> = second
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(errors, ["no earlier version of `Keep` saved a var `best`"]);
    db.set_file(
        "scripts/keep.pta",
        "component Keep {\n    var best: int? = none\n    var name: string? = none\n    var total = 0\n    on use(other) { best = 1 }\n}\n".into(),
    );
    let third = db.build(MOD, &first.ledger);
    let linked = third.linked.expect("it links");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("the component validates");
}

// ---- the prelude's free functions in a struct's and an `extend`'s functions -------

/// `min` and `max` in a struct's function and in an `extend`'s: a bare name there
/// was only the type's own, so the prelude's free functions were "not found".
const HOLDERS: &str = "struct Span {
    low: int
    high: int

    fn clamp(n: int) -> int => max(low, min(n, high))
}

extend Span {
    fn widest(a: int, b: int, c: int) -> int {
        return max(a, b, c) - min(low, high)
    }
}

component Holders {
    var out = 0

    on use(other) {
        let s = Span(low: 2, high: 9)
        out = s.clamp(40) + 100 * s.clamp(-3) + 10000 * s.widest(4, b: 7, c: 5)
    }
}
";

#[test]
fn free_functions_run_in_a_structs_and_an_extends_functions() {
    let Some(_) = backend() else { return };
    // 9, 100 * 2, 10000 * (7 - 2)
    assert_eq!(used(HOLDERS, "Holders", "holders", seen(0)), seen(50209));
}

/// The game's own case (circuit-td `build.pta`): `extend Vec3` with `min` of two
/// distances, beside the other free functions a bare name can call. (The game's
/// gap note wrote the body as a bare `min(a, b)`; a `{ }` body gives its value with
/// `return` [decisions: function bodies], so that is written here.)
#[test]
fn free_functions_check_in_an_extend_of_a_host_type() {
    let Some(backend) = backend() else { return };
    let src = "extend Vec3 {
    fn nearer(a: distance, b: distance) -> distance {
        return min(a, b)
    }

    fn farther(a: distance, b: distance) -> distance => max(a, b)

    fn roll() -> int => random(in: 1..6)

    fn stamp() -> Moment => now()
}

component Uses {
    on use(other) {}
}
";
    let b = build(&backend, &[("mod.pta", src)]);
    let errors: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

// ---- any optional compared with `none` --------------------------------------------

/// `x == none` and `x != none` ask only whether a value is there, so they need no
/// `==` of the type inside: a `Path?`, a `BlockPos?` and a struct's optional as
/// well as an `int?`, a `Vec3?` and an `Entity?`. Each comparison adds its own digit
/// to `out`, so a wrong one shows where.
const NONES: &str = "struct Span {
    low: int
    high: int
}

component Nones {
    var out = 0
    var road: Path? = none

    fn pos(p: BlockPos?) -> int {
        if p == none { return 1 }
        return 0
    }

    fn pos_there(p: BlockPos?) -> int {
        if p != none { return 1 }
        return 0
    }

    on use(other) {
        var digits = 0
        let span: Span? = Span(low: 1, high: 2)
        let gone: Span? = none
        let n: int? = 3
        let v: Vec3? = none
        let e: Entity? = other
        if road == none { digits += 1 }
        if road != none { digits += 10 }
        digits += 100 * pos(none) + 1000 * pos_there(none)
        if span != none { digits += 10000 }
        if span == none { digits += 100000 }
        if gone == none { digits += 1000000 }
        if none != gone { digits += 10000000 }
        if n != none && v == none && e != none { digits += 100000000 }
        out = digits
    }
}
";

#[test]
fn any_optional_compares_with_none() {
    let Some(_) = backend() else { return };
    // `out`, then `road`: none, the engine's `Option` without a value.
    let part = |n: i64| [seen(n), vec![0]].concat();
    assert_eq!(used(NONES, "Nones", "nones", part(0)), part(101010101));
}
