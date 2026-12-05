//! The compiler checks screens both ways (C5; round 5, text-screens): a var the last
//! build's screen showed, taken out of the script or made no longer `sync` since, is
//! an error in the script (P0630), at its component or at the var, beside the screen
//! file's own (P0602, P0603). A single build, with no build before it, gives the
//! screen file's error alone. Against Manifold's real host bundle; without an engine
//! it fails.

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::package::ShapeLedger;
use patina_sema::Diagnostic;

#[path = "review_driver_support/engine.rs"]
mod engine;

const MOD: &str = "patina-counter";
const SCRIPT: &str = "scripts/counter.pta";
const HUD: &str = "assets/ui/hud/counter.ui.ron";

const SRC: &str = "component Counter {
    sync var clicks = 0
    sync var laps = 0

    on use(by: Player) {
        clicks += 1
        laps = clicks div 10
    }
}
";

const SCREEN: &str = "UiDocument(
    format_version: 1,
    root: HudLayer(
        root: ForEach(
            binding: \"all(patina-counter:counter, first: 4)\",
            item_var: \"e\",
            template: HBox(children: [
                Label(text: Bind(\"e/patina-counter:counter.clicks\")),
                Label(text: Bind(\"e/patina-counter:counter.laps\")),
            ]),
        ),
    ),
)
";

fn db(src: &str, screen: &str) -> Db {
    let backend = engine::backend().expect("an engine");
    let mut db = Db::new(Arc::clone(&backend));
    db.set_file(SCRIPT, src.to_string());
    db.set_screen(HUD, screen.to_string());
    db
}

fn build(db: &mut Db) -> Build {
    db.build(MOD, &ShapeLedger::default())
}

fn with_code<'b>(b: &'b Build, code: &str) -> Vec<&'b Diagnostic> {
    b.diagnostics.iter().filter(|d| d.code == code).collect()
}

fn text<'s>(src: &'s str, d: &Diagnostic) -> &'s str {
    &src[d.range.start as usize..d.range.end as usize]
}

/// A screen's var made no longer `sync` is the script's error at the var, whose quick
/// fix puts `sync` back; the screen says its own.
#[test]
fn a_shown_var_made_unsynced_is_an_error_at_the_var() {
    let mut db = db(SRC, SCREEN);
    assert!(!build(&mut db).has_errors(), "the first build is clean");
    let unsynced = SRC.replace("sync var laps", "var laps");
    db.set_file(SCRIPT, unsynced.clone());
    let b = build(&mut db);
    let script = with_code(&b, "P0630");
    assert_eq!(script.len(), 1, "{:#?}", b.diagnostics);
    let d = script[0];
    assert_eq!(d.file, SCRIPT);
    assert_eq!(text(&unsynced, d), "laps");
    assert!(
        d.message.contains("counter.ui.ron (line 9)"),
        "{}",
        d.message
    );
    assert!(d.message.contains("without `sync`"), "{}", d.message);
    let fix = &d.fixes[0];
    assert_eq!(fix.edits[0].insert, "sync ");
    assert_eq!(fix.edits[0].file.as_deref(), Some(SCRIPT));
    let at = fix.edits[0].range.start as usize;
    assert!(unsynced[at..].starts_with("var laps"));
    // The screen file's own error stays.
    let screen = with_code(&b, "P0603");
    assert_eq!(screen.len(), 1);
    assert_eq!(screen[0].file, HUD);
    // It stays the script's error at the next build, until `sync` is back.
    let again = build(&mut db);
    assert_eq!(
        with_code(&again, "P0630").len(),
        1,
        "{:#?}",
        again.diagnostics
    );
    db.set_file(SCRIPT, SRC.to_string());
    let fixed = build(&mut db);
    assert!(!fixed.has_errors(), "{:#?}", fixed.diagnostics);
}

/// A screen's var taken out of the script is the script's error at its component,
/// naming the screen and the binding's line; the screen says its own.
#[test]
fn a_shown_var_taken_away_is_an_error_at_its_component() {
    let mut db = db(SRC, SCREEN);
    assert!(!build(&mut db).has_errors());
    let removed = SRC
        .replace("    sync var laps = 0\n", "")
        .replace("        laps = clicks div 10\n", "");
    db.set_file(SCRIPT, removed.clone());
    let b = build(&mut db);
    let script = with_code(&b, "P0630");
    assert_eq!(script.len(), 1, "{:#?}", b.diagnostics);
    let d = script[0];
    assert_eq!(d.file, SCRIPT);
    assert_eq!(text(&removed, d), "Counter");
    assert!(
        d.message
            .starts_with("`laps` is shown by counter.ui.ron (line 9)"),
        "{}",
        d.message
    );
    assert_eq!(with_code(&b, "P0602").len(), 1);
    assert_eq!(with_code(&b, "P0602")[0].file, HUD);
}

/// One build, with none before it, can't tell an edit of the script from a binding
/// written wrong: the screen file says it alone. So does a build after an edit that
/// took the binding out of the screen too.
#[test]
fn the_script_says_nothing_without_a_build_that_showed_the_var() {
    let unsynced = SRC.replace("sync var laps", "var laps");
    let mut db = db(&unsynced, SCREEN);
    let b = build(&mut db);
    assert_eq!(with_code(&b, "P0603").len(), 1);
    assert!(with_code(&b, "P0630").is_empty(), "{:#?}", b.diagnostics);

    let mut db = self::db(SRC, SCREEN);
    assert!(!build(&mut db).has_errors());
    db.set_file(SCRIPT, unsynced);
    db.set_screen(
        HUD,
        SCREEN.replace(
            "                Label(text: Bind(\"e/patina-counter:counter.laps\")),\n",
            "",
        ),
    );
    let b = build(&mut db);
    assert!(!b.has_errors(), "{:#?}", b.diagnostics);
}
