//! Review findings T6 (= R11) and T3's ladder half: the conformance ladder is held
//! to its committed counts, a mistake passes only when its error is the designed
//! one, and a ladder with no engine does not quietly lose three rungs.
//!
//! `the_ladder_holds` climbs the real ladder and compares it with `docs/ladder.md`:
//! it is what makes "a rung's count only goes up" a thing `cargo test` checks.
//! It needs the engine's files (`PATINA_MANIFOLD_ENGINE`, or the checkout linked at
//! `engine/`); without them it fails, unless `PATINA_SKIP_ENGINE_TESTS=1`.

use std::path::{Path, PathBuf};
use std::process::Command;

use patina_corpus::ladder::{self, Expected, compare, mistake_matches};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn engine() -> Option<PathBuf> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("engine"));
    if engine
        .join("crates/manifold-wasm-abi/wit/host.json")
        .exists()
    {
        return Some(engine);
    }
    if std::env::var_os("PATINA_SKIP_ENGINE_TESTS").is_some_and(|v| v == "1") {
        eprintln!("PATINA_SKIP_ENGINE_TESTS=1: skipped, nothing checked");
        return None;
    }
    panic!(
        "no engine: set PATINA_MANIFOLD_ENGINE to a Manifold checkout (or link one at engine/); \
         PATINA_SKIP_ENGINE_TESTS=1 skips the tests that need it"
    );
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn examples() -> Vec<PathBuf> {
    let mut files = Vec::new();
    walk(&root().join("examples"), &mut files);
    files.sort();
    files
}

const COMMITTED: &str = "# Conformance ladder

| Rung | Passing |
|---|---|
| 1. parses (tree parser) | 2 of 3 |
| 2. checks with no errors | 2 of 3 |
| 3. mistakes: expected first error | 1 of 2 |
| 4. compiles to a component | 1 of 3 |

## parses

- pass: `a.pta`
- pass: `b.pta`
- `c.pta`: 4:1 expected an item

## checks

- pass: `a.pta`
- pass: `b.pta`
- `c.pta`: does not parse yet

## mistakes

- pass: `mistakes/m1.pta`
- `mistakes/m2.pta`: wanted line 3 `x`: no; got line 4 `y`: other

## compiles

- pass: `a.pta`
- `b.pta`: scripts/b.pta: not built yet
";

#[test]
fn a_ladder_that_held_or_rose_compares_clean() {
    assert_eq!(compare(COMMITTED, COMMITTED), Vec::<String>::new());
    // A failure's words may change, a pass may gain a note, an entry may start to
    // pass, a new entry may fail.
    let risen = COMMITTED
        .replace("- `c.pta`: 4:1 expected an item", "- pass: `c.pta`")
        .replace(
            "- `c.pta`: does not parse yet",
            "- `c.pta`: 9:2 no type `T`",
        )
        .replace(
            "- pass: `mistakes/m1.pta`",
            "- pass: `mistakes/m1.pta` (help differs)",
        )
        .replace(
            "- `b.pta`: scripts/b.pta: not built yet",
            "- pass: `b.pta`\n- `d.pta`: new",
        );
    assert_eq!(compare(COMMITTED, &risen), Vec::<String>::new());
}

#[test]
fn a_lower_count_is_said_with_the_entry_that_fell() {
    let fallen = COMMITTED.replace(
        "## checks\n\n- pass: `a.pta`\n- pass: `b.pta`\n",
        "## checks\n\n- pass: `a.pta`\n- `b.pta`: 7:3 there is no `open` here\n",
    );
    assert_eq!(
        compare(COMMITTED, &fallen),
        [
            "rung 2. checks with no errors: 1 pass, the committed ladder has 2",
            "`b.pta` passes rung `checks` in the committed ladder and does not now: 7:3 there is no `open` here"
        ]
    );
}

#[test]
fn an_entry_that_fell_is_said_though_the_count_held() {
    // One mistake starts to pass and another stops: one of one, as before.
    let swapped = COMMITTED
        .replace(
            "- pass: `mistakes/m1.pta`",
            "- `mistakes/m1.pta`: wanted line 2 `a`: m; no error",
        )
        .replace(
            "- `mistakes/m2.pta`: wanted line 3 `x`: no; got line 4 `y`: other",
            "- pass: `mistakes/m2.pta`",
        );
    assert_eq!(
        compare(COMMITTED, &swapped),
        [
            "`mistakes/m1.pta` passes rung `mistakes` in the committed ladder and does not now: wanted line 2 `a`: m; no error"
        ]
    );
    // An entry that left the ladder is one that no longer passes.
    let gone = COMMITTED.replace(
        "## compiles\n\n- pass: `a.pta`\n",
        "## compiles\n\n- pass: `z.pta`\n",
    );
    assert_eq!(
        compare(COMMITTED, &gone),
        [
            "`a.pta` passes rung `compiles` in the committed ladder and does not now (it is not in the ladder any more)"
        ]
    );
}

#[test]
fn a_rung_that_was_not_run_is_not_compared() {
    // Rung 1 alone (`--no-engine`): the other rungs are neither lower nor held.
    let end = COMMITTED.find("\n## checks").unwrap();
    assert_eq!(compare(COMMITTED, &COMMITTED[..end]), Vec::<String>::new());
    let lower = COMMITTED[..end].replace("- pass: `b.pta`", "- `b.pta`: 1:1 no");
    assert_eq!(compare(COMMITTED, &lower).len(), 2);
}

#[test]
fn a_mistake_passes_only_with_its_line_token_and_message() {
    let want = Expected::read(
        "{\n  \"line\": 7,\n  \"token\": \"90\",\n  \"message\": \"`open_angle` is used as an angle, but `90` is a \\\"plain\\\" number.\",\n  \"help\": \"Only `0` works without a unit. Write `90deg`.\",\n  \"fix\": \"Change to 90deg\"\n}\n",
    );
    assert_eq!(want.line, 7);
    assert_eq!(
        want.message,
        "`open_angle` is used as an angle, but `90` is a \"plain\" number."
    );
    assert_eq!(mistake_matches(&want, &want), Ok(None));
    // A token that only holds the designed one, another line, other words: not it.
    for got in [
        Expected {
            token: "= 90".into(),
            ..want.clone()
        },
        Expected {
            token: "9".into(),
            ..want.clone()
        },
        Expected {
            line: 8,
            ..want.clone()
        },
        Expected {
            message: "`90` is a plain number.".into(),
            ..want.clone()
        },
    ] {
        assert!(mistake_matches(&want, &got).is_err(), "{got:?}");
    }
    // The help or the fix is noted, not counted.
    let got = Expected {
        help: "Write `90deg`.".into(),
        ..want.clone()
    };
    assert_eq!(
        mistake_matches(&want, &got),
        Ok(Some("help differs".into()))
    );
    let got = Expected {
        help: String::new(),
        fix: String::new(),
        ..want.clone()
    };
    assert_eq!(
        mistake_matches(&want, &got),
        Ok(Some("help and fix differs".into()))
    );
}

#[test]
fn the_ladder_holds() {
    let Some(engine) = engine() else { return };
    let backend = ladder::backend(&engine).expect("the host bundle");
    let base = ladder::base_checkout(&root()).expect(
        "no base library: set PATINA_MANIFOLD_BASE to a manifold-base checkout (or link one at \
         base/)",
    );
    let climbed = ladder::run(&root(), &examples(), Some(&backend), Some(&base));
    let committed = std::fs::read_to_string(root().join("docs/ladder.md")).unwrap();
    let lower = compare(&committed, &climbed.report());
    assert!(
        lower.is_empty(),
        "the ladder is lower than docs/ladder.md:\n{}",
        lower.join("\n")
    );
    // Every rung ran, and every folder that names the base library is built on its
    // code: no stand-ins are left (ladder-on-base 2).
    assert!(climbed.engine);
    assert!(!climbed.checks.pass.is_empty() && !climbed.compiles.pass.is_empty());
    let report = climbed.report();
    assert!(
        !report.contains("## stand-ins")
            && report.contains("- `examples/scripts/03-minigame`\n")
            && report.contains("- `examples/scripts/11-questbook`\n"),
        "{report}"
    );
    // The freeze spell's folder is its three mods (rung 8), and the page says so:
    // the nova is built without the belt mod, which it does not depend on.
    assert!(
        report.contains(
            "## mods\n"
        ) && report.contains(
            "- `examples/scripts/09-freeze-spell`: `base`, `frostcraft` (depends on `base`), `beltworks` (depends on `base`)"
        ),
        "{report}"
    );
    let passes = |rung: &ladder::Rung, name: &str| rung.pass.iter().any(|(n, _)| n == name);
    assert!(passes(
        &climbed.compiles,
        "examples/scripts/09-freeze-spell/frost_nova.pta"
    ));
    assert!(passes(
        &climbed.compiles,
        "examples/scripts/09-freeze-spell/base__freezable.pta"
    ));
    assert!(passes(
        &climbed.mistakes,
        "examples/scripts/09-freeze-spell/mistakes/r1.pta"
    ));
    // A comparison is on rung 1 alone, and its folder's script is built without it
    // (rung 17): the minigame compiles, and nowait is on no other rung.
    let nowait = "examples/scripts/03-minigame/compare/nowait.pta";
    assert_eq!(climbed.comparisons, [nowait]);
    assert!(passes(&climbed.parses, nowait));
    for rung in [&climbed.checks, &climbed.mistakes, &climbed.compiles] {
        assert!(!passes(rung, nowait) && !rung.fail.iter().any(|(n, _)| n == nowait));
    }
    assert!(passes(
        &climbed.compiles,
        "examples/scripts/03-minigame/king_of_the_hill.pta"
    ));
    assert!(report.contains("## comparisons\n") && report.contains(&format!("- `{nowait}`\n")));
}

/// A script in a folder's `compare/` counts on rung 1 and is listed as a comparison,
/// with no engine as with one (rung 17).
#[test]
fn a_comparison_counts_on_rung_one_alone() {
    let climbed = ladder::run(&root(), &examples(), None, None);
    let nowait = "examples/scripts/03-minigame/compare/nowait.pta";
    assert_eq!(climbed.comparisons, [nowait]);
    assert!(climbed.parses.pass.iter().any(|(n, _)| n == nowait));
    let report = climbed.report();
    assert!(
        report.contains("\n## comparisons\n") && report.contains(&format!("- `{nowait}`\n")),
        "{report}"
    );
    // The report's comparisons are no rung: a check reads them as nothing that fell.
    assert!(compare(&report, &report).is_empty());
}

/// `patina-corpus <args> <root>` with no engine to be found.
fn corpus(args: &[&str], root: &Path) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-corpus"))
        .args(args)
        .arg(root)
        .env_remove("PATINA_MANIFOLD_ENGINE")
        .output()
        .expect("the corpus tool runs");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A copy of the examples and the committed ladder in a folder with no engine.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("patina-ladder-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for file in examples() {
            let to = dir.join(file.strip_prefix(root()).unwrap());
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(&file, &to).unwrap();
        }
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::copy(root().join("docs/ladder.md"), dir.join("docs/ladder.md")).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn t3_a_ladder_with_no_engine_stops_instead_of_losing_three_rungs() {
    let scratch = Scratch::new("no-engine");
    let ladder_file = scratch.0.join("docs/ladder.md");
    let before = std::fs::read_to_string(&ladder_file).unwrap();
    for args in [vec!["--ladder"], vec!["--ladder", "--check"]] {
        let (code, _, err) = corpus(&args, &scratch.0);
        assert_eq!(code, Some(2), "{args:?}: {err}");
        assert!(err.contains("no engine at"), "{err}");
        assert!(err.contains("--no-engine"), "{err}");
    }
    assert_eq!(std::fs::read_to_string(&ladder_file).unwrap(), before);

    // Asked for rung 1 alone, it prints that rung and writes nothing.
    let (code, out, err) = corpus(&["--ladder", "--no-engine"], &scratch.0);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("| 1. parses (tree parser) | "), "{out}");
    assert!(out.contains("| 2.-4. | (not run: no engine) |"), "{out}");
    assert_eq!(std::fs::read_to_string(&ladder_file).unwrap(), before);

    // And compares that rung alone.
    let (code, out, err) = corpus(&["--ladder", "--check", "--no-engine"], &scratch.0);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.starts_with("ladder: holds ("), "{out}");

    // A script that stops parsing is a lower rung 1: exit 1, nothing written.
    let hinge = scratch.0.join("examples/scripts/01-door/hinge.pta");
    let text = std::fs::read_to_string(&hinge).unwrap();
    std::fs::write(&hinge, format!("component {{\n{text}")).unwrap();
    let (code, _, err) = corpus(&["--ladder", "--check", "--no-engine"], &scratch.0);
    assert_eq!(code, Some(1), "{err}");
    assert!(
        err.contains("`examples/scripts/01-door/hinge.pta` passes rung `parses` in the committed ladder and does not now"),
        "{err}"
    );
    assert_eq!(std::fs::read_to_string(&ladder_file).unwrap(), before);
}
