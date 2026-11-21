//! versioning-1 (Q7, O5): renames that keep saved state, built against Manifold's
//! real host bundle (`specs/versioning-1.md`). An enum case's `was` reaches each
//! part's `variants_were` at every place the part holds the enum; a struct's `was`
//! gives its old names to `names`, a trait value's struct names; each mistake has its
//! error. Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// Part `local`'s `variants_were` rows: the place, the old case, the case now.
fn variants_were(decls: &patina_host::Value, local: &str) -> Vec<(String, String, String)> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return items(at(c, "persist.variants_were"))
                    .iter()
                    .map(|r| {
                        (
                            text(at(r, "field")).to_string(),
                            text(at(r, "was")).to_string(),
                            text(at(r, "now")).to_string(),
                        )
                    })
                    .collect();
            }
        }
    }
    panic!("no part `{local}` declared");
}

fn row(field: &str, was: &str, now: &str) -> (String, String, String) {
    (field.into(), was.into(), now.into())
}

// ---- V1. an enum case's `was` (O5) --------------------------------------------------

/// Every place a part may hold an enum: a var, a list's struct's field, a map's key
/// and value, an optional, an optional struct's field. `Log` (an enum whose cases
/// carry values) can't be kept in a var, so only its declaration is checked.
const STATION: &str = "enum Weather { clear, rain was drizzle, storm was [gale, squall] }

struct Day {
    sky: Weather = .clear
    n: int = 0
}

enum Log {
    seen(sky: Weather, at: int)
    nothing
}

enum Signal { quiet, loud was noisy }

component Station {
    var sky = Weather.clear
    var days: [Day] = []
    var by_sky: [Weather: int] = [:]
    var ranked: [int: Weather] = [:]
    var maybe: Weather? = none
    var best: Day? = none
    var count = 0
    sync var shown = Signal.quiet
}
";

#[test]
fn a_renamed_case_reaches_every_place_a_part_holds_its_enum() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", STATION)]));
    let decls = declared(&backend, &linked);
    let weather = |field: &str| {
        vec![
            row(field, "drizzle", "rain"),
            row(field, "gale", "storm"),
            row(field, "squall", "storm"),
        ]
    };
    let mut want = Vec::new();
    for field in [
        "sky",
        "days.sky",
        "by_sky.key",
        "ranked.value",
        "maybe",
        "best.sky",
    ] {
        want.extend(weather(field));
    }
    assert_eq!(variants_were(&decls, "station"), want);
    // Each part its own: the synced part's enum, and none of `Weather`.
    assert_eq!(
        variants_were(&decls, "station--public"),
        [row("shown", "noisy", "loud")]
    );
}

#[test]
fn a_mod_that_renames_no_case_declares_no_rows() {
    let Some(backend) = backend() else { return };
    let plain = STATION
        .replace(" was drizzle", "")
        .replace(" was [gale, squall]", "")
        .replace(" was noisy", "");
    let linked = linked(build(&backend, &[("mod.pta", &plain)]));
    let decls = declared(&backend, &linked);
    assert!(variants_were(&decls, "station").is_empty());
    assert!(variants_were(&decls, "station--public").is_empty());
}

#[test]
fn an_old_case_name_is_no_case_now_and_is_given_once() {
    let Some(backend) = backend() else { return };
    for (from, to, want) in [
        (
            "storm was [gale, squall]",
            "storm was [gale, clear]",
            (
                "P0976",
                "`clear` can't be an old name: `Weather` has a case `clear` now",
            ),
        ),
        (
            "storm was [gale, squall]",
            "storm was [gale, drizzle]",
            ("P0977", "`drizzle` is given as an old name twice"),
        ),
        (
            "seen(sky: Weather, at: int)",
            "seen(sky: Weather, at: int) was nothing",
            (
                "P0976",
                "`nothing` can't be an old name: `Log` has a case `nothing` now",
            ),
        ),
    ] {
        let src = STATION.replace(from, to);
        let b = build(&backend, &[("mod.pta", &src)]);
        let (code, message) = first_error(&b);
        assert_eq!((code, message.as_str()), want, "{to}");
    }
}

// ---- V2. a struct's `was` (Q7) ------------------------------------------------------

/// A shape noted: its area, its name in a `string` and its names. `note` is `pub`, so
/// the generic function stays beside the copies the mod's own calls use.
const KEEPER: &str = "trait Shape {
    fn area() -> int => 0
}

struct Plate: Shape was Square {
    side: int = 1
    fn area() -> int => side * side
}

struct Speck: Shape {}

component Keeper {
    var area = 0
    var name = \"\"
    var names: [string] = []

    pub fn note(s: Shape) {
        area = s.area()
        name = \"{s}\"
        names = s.names
    }

    on use(other) {
        if area == 0 { note(Plate(side: 3)) } else { note(Speck()) }
    }
}
";

/// The keeper's part: its area, name and names.
fn keeper(area: i64, name: &str, names: &[&str]) -> Vec<u8> {
    let mut b = Bytes::default()
        .int(area)
        .text(name)
        .uint(names.len() as u64);
    for n in names {
        b = b.text(n);
    }
    b.done()
}

/// One `use` of the keeper built from `src`, its part starting as `start`: the part
/// after.
fn used(src: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("keeper")), start);
    let mut run = Run::new(&linked, h);
    run.dispatch("Keeper", "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part("keeper"))].clone()
}

#[test]
fn names_lists_a_structs_names_todays_first() {
    let Some(_) = backend() else { return };
    assert_eq!(
        used(KEEPER, keeper(0, "", &[])),
        keeper(9, "Plate", &["Plate", "Square"])
    );
    // Two old names, newest first.
    let two = KEEPER.replace("was Square", "was Square, Tile");
    assert_eq!(
        used(&two, keeper(0, "", &[])),
        keeper(9, "Plate", &["Plate", "Square", "Tile"])
    );
    // A struct with no old names: its name alone.
    assert_eq!(
        used(KEEPER, keeper(9, "Plate", &[])),
        keeper(0, "Speck", &["Speck"])
    );
}

#[test]
fn names_runs_in_the_generic_function_too() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", KEEPER)]));
    let has = |n: &str| linked.pir.functions.iter().any(|f| f.name == n);
    assert!(has("Keeper.note"), "the generic function stays");
    assert!(has("Keeper.note#Plate") && has("Keeper.note#Speck"));
    assert!(
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name.starts_with("patina.data.names.")),
        "the names function"
    );
}

#[test]
fn an_old_struct_name_is_no_struct_now_and_is_given_once() {
    let Some(backend) = backend() else { return };
    for (to, want) in [
        (
            "struct Plate: Shape was Speck {",
            (
                "P0976",
                "`Speck` can't be an old name: a struct is named `Speck` now",
            ),
        ),
        (
            "struct Plate: Shape was Square, Square {",
            ("P0977", "`Square` is given as an old name twice"),
        ),
    ] {
        let src = KEEPER.replace("struct Plate: Shape was Square {", to);
        let b = build(&backend, &[("mod.pta", &src)]);
        let (code, message) = first_error(&b);
        assert_eq!((code, message.as_str()), want, "{to}");
    }
    // Two structs that both say they were `Square`.
    let src = KEEPER.replace(
        "struct Speck: Shape {}",
        "struct Speck: Shape was Square {}",
    );
    let b = build(&backend, &[("mod.pta", &src)]);
    let (code, message) = first_error(&b);
    assert_eq!(
        (code, message.as_str()),
        ("P0977", "`Square` is given as an old name twice")
    );
}
