//! D4: functions and constants at the top of a file, compiled. Each mod is built
//! from strings through every stage against Manifold's real host bundle and its
//! linked module run on a scripted host (`patina_interp::scripted`). Fails without
//! an engine.
//!
//! - Any of the mod's code calls a top-level function and reads a top-level
//!   constant by its bare name, from any file: a component, a struct's function and
//!   another top-level function.
//! - The closest name wins: a component's own function or setting, then the top of
//!   the files.
//! - Refused: a name the language's own function has, a name two files declare, a
//!   `pub` one, a constant that is no value written out, a top-level function that
//!   waits or reads `entity`.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(files: &[(&str, &str)], component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, files));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

const HELPERS: &str = "let base_cost = 40
let bonus = 3

fn cost(level: int) -> int => base_cost + level * 10

fn doubled(n: int) -> int {
    return twice(n) + bonus - bonus
}

fn twice(n: int) -> int => n * 2
";

const TOWER: &str = "struct Plan {
    level: int

    fn price() -> int => cost(level)
}

component Tower {
    var out = 0

    on use(other) {
        let p = Plan(level: 2)
        out = cost(1) + doubled(bonus) + p.price() * 100
    }
}
";

#[test]
fn a_top_level_function_and_constant_run_from_any_file() {
    let Some(_) = backend() else { return };
    // cost(1) = 50; doubled(3) = 6; Plan(2).price() = 60, so 6000.
    let files = [("helpers.pta", HELPERS), ("tower.pta", TOWER)];
    assert_eq!(used(&files, "Tower", "tower", seen(0)), seen(6056));
}

const SHADOWED: &str = "let reach = 5

fn score() -> int => 1

component Near {
    let reach = 7
    var out = 0

    fn score() -> int => 100

    on use(other) {
        out = reach + score()
    }
}
";

#[test]
fn a_components_own_name_is_closer_than_the_top_of_the_file() {
    let Some(_) = backend() else { return };
    assert_eq!(
        used(&[("mod.pta", SHADOWED)], "Near", "near", seen(0)),
        seen(107)
    );
}

fn error_of(files: &[(&str, &str)]) -> (&'static str, String) {
    let backend = backend().expect("an engine");
    let b = build(&backend, files);
    let (code, message) = first_error(&b);
    (code, message)
}

/// A refused program: its files (name and source), the code refused with, and words the message holds.
type Refused<'a> = (&'a [(&'a str, &'a str)], &'a str, &'a str);

#[test]
fn refused_top_level_declarations() {
    let Some(_) = backend() else { return };
    let cases: &[Refused] = &[
        (
            &[("mod.pta", "fn max(a: int) -> int => a\n")],
            "P0420",
            "language's own",
        ),
        (
            &[
                ("a.pta", "fn grow(n: int) -> int => n + 1\n"),
                ("b.pta", "fn grow(n: int) -> int => n + 2\n"),
            ],
            "P0420",
            "already",
        ),
        (
            &[("mod.pta", "let size = 2\nfn size() -> int => 3\n")],
            "P0420",
            "twice",
        ),
        (
            &[("mod.pta", "pub fn grow(n: int) -> int => n + 1\n")],
            "P0419",
            "isn't offered",
        ),
        (
            &[("mod.pta", "let costs = [1, 2, 3]\n")],
            "P0419",
            "constant",
        ),
        (
            &[("mod.pta", "fn pause() {\n    wait 1s\n}\n")],
            "P0815",
            "top of a file",
        ),
        (
            &[("mod.pta", "fn whose() -> Entity => entity\n")],
            "P0441",
            "top of a file",
        ),
    ];
    for (files, code, words) in cases {
        let (got, message) = error_of(files);
        assert_eq!(got, *code, "{files:?}: {message}");
        assert!(message.contains(words), "{files:?}: {message}");
    }
}
