//! Proofs of D4's functions and constants at the top of a file (decision-proofs,
//! unit r4/proofs-b): every kind of the mod's code calls one (an `extend`'s, a
//! block's, an item's, editor code and client code), the closest name wins (a local
//! before the top of the files, an entity's function last), and a constant is
//! lowercase, no setting, and offered to no other mod (`internal` too). Each mod is
//! built from strings against Manifold's real host bundle; fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// One `use` of `component` on entity 4, its part `local` starting at `start`: the
/// part after.
fn used(files: &[(&str, &str)], component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, files));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

/// The build's errors, as (code, message).
fn errors(files: &[(&str, &str)]) -> Vec<(&'static str, String)> {
    let backend = backend().expect("an engine");
    let b = build(&backend, files);
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

const HELPERS: &str = "let bonus = 3

fn twice(n: int) -> int => n * 2
";

const EXTENDED: &str = "struct Plan {
    level: int
}

extend Plan {
    fn price() -> int => twice(level) + bonus
}

component Shop {
    var out = 0

    on use(other) {
        out = Plan(level: 5).price()
    }
}
";

/// An `extend`'s function calls a top-level function and reads a constant.
#[test]
fn an_extends_function_calls_a_top_level_function() {
    let Some(_) = backend() else { return };
    let files = [("helpers.pta", HELPERS), ("shop.pta", EXTENDED)];
    assert_eq!(used(&files, "Shop", "shop", seen(0)), seen(13));
}

const BLOOM_DEF: &str = r#"Block(
    name: "game:bloom",
    properties: [(name: "stage", kind: Int(min: 0, max: 15), default: 0)],
)"#;

/// A block's code calls a top-level function and reads a constant, from another
/// file: it builds.
#[test]
fn a_blocks_code_calls_a_top_level_function() {
    let Some(backend) = backend() else { return };
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read("bloom.ron", BLOOM_DEF).expect("a definition"));
    let b = build_with(
        &backend,
        &[
            ("helpers.pta", HELPERS),
            (
                "bloom.pta",
                "block Bloom {
    on use(player: Player) {
        if twice(1) + bonus == 5 { block.stage = 1 }
    }
}
",
            ),
        ],
        a,
    );
    let errors: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert_eq!(errors, [], "bloom.pta builds");
}

/// A block has no `on start` (P0475): its cells start at its type's values.
#[test]
fn a_block_has_no_on_start() {
    let Some(backend) = backend() else { return };
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read("bloom.ron", BLOOM_DEF).expect("a definition"));
    let b = build_with(
        &backend,
        &[(
            "bloom.pta",
            "block Bloom {
    on start {
        block.stage = 1
    }
}
",
        )],
        a,
    );
    let codes: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert!(codes.iter().any(|(c, _)| *c == "P0475"), "{codes:?}");
}

/// An item's code and editor code (a gizmo) call a top-level function and read a
/// constant, from another file: each builds.
#[test]
fn an_item_and_editor_code_call_a_top_level_function() {
    let Some(_) = backend() else { return };
    let hinge = read("examples/scripts/01-door/hinge.pta");
    let cases: [(&str, String); 2] = [
        (
            "lamp.pta",
            "item Lamp: Carried {
    sync var lit = 0

    on equipped(slot: Slot) {
        lit = twice(lit) + bonus
    }
}
"
            .to_string(),
        ),
        (
            "hinge_gizmo.pta",
            "gizmo for Hinge {
    on draw(selected: bool) {
        if selected {
            draw.label(\"{twice(bonus)}\", at: pivot.position)
        }
    }
}
"
            .to_string(),
        ),
    ];
    for (file, src) in &cases {
        let files = [
            ("helpers.pta", HELPERS),
            ("hinge.pta", hinge.as_str()),
            (*file, src.as_str()),
        ];
        assert_eq!(errors(&files), [], "{file} builds");
    }
}

/// Client code calls a top-level function that only computes, as it calls a
/// struct's.
#[test]
fn client_code_calls_a_top_level_function() {
    let Some(_) = backend() else { return };
    let src = "component Hero {
    sync var level = 1
}

client component HeroLook {
    needs hero: Hero
    var shown = 0

    on frame {
        shown = twice(hero.level) + bonus
    }
}
";
    assert_eq!(errors(&[("helpers.pta", HELPERS), ("hero.pta", src)]), []);
}

const CLOSEST: &str = "let reach = 5

fn play_sound(n: int) -> int => n * 100

component Near {
    var out = 0

    fn local_first() -> int {
        let reach = 9
        return reach
    }

    on use(other) {
        out = local_first() + play_sound(1) + reach * 1000
    }
}
";

/// The closest name wins: a local before the top of the files, and the top of the
/// files before a function of the entity (`play_sound`).
#[test]
fn a_local_wins_and_an_entitys_function_comes_last() {
    let Some(_) = backend() else { return };
    // 9 (the local), 100 (the top-level `play_sound`), 5000 (the constant).
    assert_eq!(
        used(&[("mod.pta", CLOSEST)], "Near", "near", seen(0)),
        seen(5109)
    );
    // With no top-level one, `play_sound` is the entity's.
    let entity_s = "component Near {
    let chime = @base:door_creak
    var out = 0

    on use(other) {
        play_sound(chime)
        out = 1
    }
}
";
    assert_eq!(errors(&[("mod.pta", entity_s)]), []);
}

/// `internal` on a top-level function or constant is P0419, as `pub` is: neither is
/// offered to other mods yet.
#[test]
fn internal_on_a_top_level_item_is_refused() {
    let Some(_) = backend() else { return };
    for src in [
        "internal fn grow(n: int) -> int => n + 1\n",
        "internal let size = 2\n",
    ] {
        let got = errors(&[("mod.pta", src)]);
        assert_eq!(got.len(), 1, "{src}: {got:?}");
        assert_eq!(got[0].0, "P0419", "{src}: {got:?}");
        assert!(got[0].1.contains("isn't offered"), "{src}: {got:?}");
    }
}

/// A top-level constant's name is lowercase, as every value's is [C8].
#[test]
fn a_top_level_constants_name_is_lowercase() {
    let Some(_) = backend() else { return };
    let got = errors(&[(
        "mod.pta",
        "let Most = 3\n\ncomponent Pile {\n    var n = 0\n\n    on use(other) { n = Most }\n}\n",
    )]);
    assert_eq!(got.len(), 1, "a capitalized constant is refused: {got:?}");
    assert_eq!(got[0].0, "P0405", "{got:?}");
    assert!(got[0].1.contains("start with a small letter"), "{got:?}");
}

/// A top-level constant is no setting: the build declares no settings part for it,
/// so no data file can change it.
#[test]
fn a_top_level_constant_is_no_setting() {
    let Some(backend) = backend() else { return };
    let src = "let bonus = 3

component Pile {
    var n = 0

    on use(other) { n = bonus }
}
";
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let decls = declared(&backend, &linked);
    let text = format!("{decls:?}");
    assert!(
        !text.contains("--settings"),
        "no settings part is declared: {text}"
    );
    assert!(!text.contains("bonus"), "the constant is no part's: {text}");
}
