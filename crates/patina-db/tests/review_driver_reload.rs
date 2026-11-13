//! Review findings R4, R8 and R9: what the reload check says of a save, against what
//! the engine does with it. Each case is a session that saves as `patina watch`
//! does; the baseline is the build the game last received.

mod review_driver_support;

use std::collections::BTreeMap;

use patina_db::Build;
use patina_sema::Assets;
use review_driver_support::{Session, assets, backend, scripts};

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
