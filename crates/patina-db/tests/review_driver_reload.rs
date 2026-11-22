//! Review findings R4, R8 and R9: what the reload check says of a save, against what
//! the engine does with it. Each case is a session that saves as `patina watch`
//! does; the baseline is the build the game last received.

mod review_driver_support;

use std::collections::BTreeMap;

use patina_db::Build;
use patina_sema::Assets;
use review_driver_support::{Session, assets, backend, read, scripts};

type Files = BTreeMap<String, String>;

fn inline(text: &str) -> Files {
    [("scripts/counter.pta".to_string(), text.to_string())].into()
}

/// The reload check's warnings of a build: (code, line, message).
fn warnings(s: &Session, b: &Build) -> Vec<(&'static str, u32, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.code.starts_with("P097"))
        .map(|d| {
            let text = s.db.file(&d.file).unwrap_or("");
            let line = patina_syntax::LineIndex::new(text)
                .line_col(d.range.start)
                .line;
            (d.code, line, d.message.clone())
        })
        .collect()
}

fn saved(s: &mut Session, files: &Files) -> Vec<(&'static str, u32, String)> {
    let b = s.save(files);
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    warnings(s, &b)
}

/// [`saved`], published: the release an upgrade reads (D09).
fn released(s: &mut Session, files: &Files) -> Vec<(&'static str, u32, String)> {
    let b = s.publish(files);
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    warnings(s, &b)
}

#[test]
fn r4_a_component_that_a_save_removes_is_said() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(
        &backend,
        "patina-door",
        assets(&["patina-door", "test-patina"]),
    );
    let door = scripts("patina-door");
    assert_eq!(saved(&mut s, &door), []);
    // The script deleted.
    let mut without = door.clone();
    without.remove("scripts/door_log.pta");
    let b = s.save(&without);
    assert!(b.linked.is_some());
    let w: Vec<_> = b.diagnostics.iter().filter(|d| d.code == "P0972").collect();
    assert_eq!(w.len(), 1, "{:#?}", s.rendered(&b));
    assert_eq!(
        w[0].message,
        "this save removes the component `DoorLog`: every entity that has one loses it, and its `openings` with it"
    );
    assert_eq!(w[0].file, "scripts/door_log.pta");
    assert!(!w[0].is_error());
    // Said once: the next save has nothing to lose.
    assert_eq!(saved(&mut s, &without), []);
    // The script emptied is the same save.
    let mut s = Session::new(
        &backend,
        "patina-door",
        assets(&["patina-door", "test-patina"]),
    );
    saved(&mut s, &door);
    let mut emptied = door.clone();
    emptied.insert("scripts/door_log.pta".into(), String::new());
    let w = saved(&mut s, &emptied);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0, "P0972");
}

#[test]
fn a_component_with_no_vars_removed_is_said_too() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    let two = "component Counter {
    sync var clicks = 0
    on use(by: Player) {
        clicks += 1
    }
}
component Bell {
    on use(by: Player) {
        by.tell(\"Ding.\")
    }
}
";
    assert_eq!(saved(&mut s, &inline(two)), []);
    let one = &two[..two.find("component Bell").unwrap()];
    assert_eq!(
        saved(&mut s, &inline(one)),
        [(
            "P0972",
            1,
            "this save removes the component `Bell`: every entity that has one loses it".into()
        )]
    );
}

const BELT: &str = "pub trait Freezable {
    fn freeze(duration: time) acts
}

trait Quiet {
    fn hush() acts
}

component Conveyor: Freezable, Quiet {
    sync var frozen = false
    fn freeze(duration: time) acts {
        frozen = true
    }
    fn hush() acts { }
}
";

/// Rung 8: a component that stops offering a trait other mods can ask for is
/// said at the save, once; a trait the mod keeps to itself is nobody else's.
#[test]
fn a_component_that_stops_offering_a_trait_is_said() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "belt", Assets::default());
    assert_eq!(saved(&mut s, &inline(BELT)), []);
    // The private trait dropped: no other mod could find the conveyor by it.
    let quiet = BELT
        .replace(": Freezable, Quiet", ": Freezable")
        .replace("    fn hush() acts { }\n", "");
    assert_eq!(saved(&mut s, &inline(&quiet)), []);
    // The public one dropped.
    let plain = quiet.replace("Conveyor: Freezable", "Conveyor").replace(
        "fn freeze(duration: time) acts {",
        "fn freeze(duration: time) {",
    );
    assert_eq!(
        saved(&mut s, &inline(&plain)),
        [(
            "P0974",
            9,
            "`Conveyor` no longer offers `Freezable`: other mods will stop finding it.".into()
        )]
    );
    assert_eq!(saved(&mut s, &inline(&plain)), []);
    // Offered again, and the trait no longer `pub`: the same loss to other mods.
    assert_eq!(saved(&mut s, &inline(&quiet)), []);
    let kept = quiet.replace("pub trait", "trait");
    let w = saved(&mut s, &inline(&kept));
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].0, "P0974");
}

const KINDS: &str = "enum Mode { a, b }

component Counter {
    sync var clicks = 0
    sync var label = 0
    sync var t = 0s
    sync var mode = Mode.a

    on use(by: Player) {
        clicks += 1
    }
}
";

const RESETS: &str =
    "`label` was an int and is now a string: every copy starts it again at its starting value";

#[test]
fn r9_an_upgrade_carries_only_the_vars_it_sets() {
    let Some(backend) = backend() else { return };
    // Control: no upgrade.
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    assert_eq!(released(&mut s, &inline(KINDS)), []);
    let text = KINDS.replace("sync var label = 0", "sync var label = \"\"");
    assert_eq!(saved(&mut s, &inline(&text)), [("P0971", 5, RESETS.into())]);

    // An upgrade that sets another var says nothing about `label`.
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    assert_eq!(released(&mut s, &inline(KINDS)), []);
    let upgrading = KINDS.replace(
        "    sync var mode = Mode.a\n",
        "    sync var mode = Mode.a\n    sync var extra = 0\n\n    upgrade(old) {\n        if let c = old.clicks { clicks = c }\n    }\n",
    );
    assert_eq!(saved(&mut s, &inline(&upgrading)), []);
    let text = upgrading.replace("sync var label = 0", "sync var label = \"\"");
    assert_eq!(saved(&mut s, &inline(&text)), [("P0971", 5, RESETS.into())]);

    // An upgrade that sets `label` carries it.
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    assert_eq!(released(&mut s, &inline(KINDS)), []);
    let carrying = KINDS
        .replace("sync var label = 0", "sync var label = \"\"")
        .replace(
            "    sync var mode = Mode.a\n",
            "    sync var mode = Mode.a\n\n    upgrade(old) {\n        if let n = old.label { label = \"{n}\" }\n    }\n",
        );
    assert_eq!(saved(&mut s, &inline(&carrying)), []);
}

#[test]
fn r9_what_becomes_of_a_value_is_decided_on_declared_kinds() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    assert_eq!(saved(&mut s, &inline(KINDS)), []);
    // A time and a float are both a number to the engine: it keeps the value.
    let floated = KINDS.replace("sync var t = 0s", "sync var t = 0.0");
    assert_eq!(
        saved(&mut s, &inline(&floated)),
        [(
            "P0971",
            6,
            "`t` was a time and is now a float: every copy keeps its number".into()
        )]
    );
    // An enum that may now be missing is still that enum.
    let optional = floated.replace("sync var mode = Mode.a", "sync var mode: Mode? = none");
    assert_eq!(saved(&mut s, &inline(&optional)), []);
    // An int widens to a float.
    let wider = optional
        .replace("sync var clicks = 0", "sync var clicks = 0.0")
        .replace("clicks += 1", "clicks += 1.0");
    assert_eq!(saved(&mut s, &inline(&wider)), []);
    // A float does not go back to an int, nor an optional to a plain value.
    let narrower = wider
        .replace("sync var clicks = 0.0", "sync var clicks = 0")
        .replace("clicks += 1.0", "clicks += 1")
        .replace("sync var mode: Mode? = none", "sync var mode = Mode.a");
    assert_eq!(
        saved(&mut s, &inline(&narrower)),
        [
            (
                "P0971",
                4,
                "`clicks` was a float and is now an int: every copy starts it again at its starting value".into()
            ),
            (
                "P0971",
                7,
                "`mode` was a Mode? and is now a Mode: every copy starts it again at its starting value".into()
            )
        ]
    );
}

/// The frost staff's scripts beside a cooldown and effects of its own mod (the
/// compiler's fixtures; the test mod takes base-logic's and base-vitals', across
/// mods): these tests are about the mod's own parts.
fn frost_alone() -> BTreeMap<String, String> {
    let mut frost = scripts("patina-frost");
    for f in ["cooldown", "effects"] {
        frost.insert(
            format!("scripts/{f}.pta"),
            read(&format!("crates/patina-db/tests/fixtures/{f}.pta")),
        );
    }
    frost
}

#[test]
fn r9_a_part_that_starts_or_stops_being_sent_to_players_needs_a_restart() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(
        &backend,
        "patina-frost",
        assets(&["patina-frost", "base-standins", "base-player"]),
    );
    let frost = frost_alone();
    assert_eq!(saved(&mut s, &frost), []);
    // The predicted handler no longer uses Cooldown: its settings stay on the server.
    let mut apart = frost.clone();
    let staff = apart["scripts/frost_staff.pta"]
        .replace(
            "    needs cooldown: Cooldown              // per: player\n",
            "",
        )
        .replace("        if !cooldown.ready_for(holder) { return }\n", "")
        .replace("        cooldown.start_for(holder)\n", "");
    assert_ne!(staff, apart["scripts/frost_staff.pta"]);
    apart.insert("scripts/frost_staff.pta".into(), staff);
    let stopped = [(
        "P0970",
        "this edit needs a restart: `Cooldown`'s settings stop being sent to players' machines (no predicted code reads them any more), and the engine changes who a part is sent to only at a start",
    )];
    let w = saved(&mut s, &apart);
    assert_eq!(
        w.iter()
            .map(|(c, _, m)| (*c, m.as_str()))
            .collect::<Vec<_>>(),
        stopped
    );
    // The engine refused that reload and runs the code it had (D55): saving the
    // edit again says so again, and taking it back says nothing.
    let w = saved(&mut s, &apart);
    assert_eq!(
        w.iter()
            .map(|(c, _, m)| (*c, m.as_str()))
            .collect::<Vec<_>>(),
        stopped
    );
    assert_eq!(saved(&mut s, &frost), []);
}

#[test]
fn r8_a_built_component_carries_its_shape_and_is_still_a_component() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(
        &backend,
        "patina-frost",
        assets(&["patina-frost", "base-standins", "base-player"]),
    );
    let b = s.save(&frost_alone());
    let linked = b.linked.expect("it links");
    let shape = patina_db::ReloadShape::from_component(&linked.component).expect("the section");
    assert_eq!(Some(&shape), s.db.running());
    assert_eq!(shape.parts["cooldown--settings"].replicated, Some(true));
    assert_eq!(shape.parts["frost_staff"].replicated, Some(false));
    assert!(shape.components.contains_key("frost_staff"));
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("a component with the section validates");
}
