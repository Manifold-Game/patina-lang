//! `patina lsp`'s rename and an `upgrade` (proofs-d, C5): a var renamed follows into
//! its component's code, but an `upgrade`'s reads of `old.<var>` are the released
//! shape's names (the mod's shape ledger says a release saved `clicks`) and keep the
//! name the release had.

mod lsp_support;
use lsp_support::*;

use serde_json::{Value, json};

/// The counter with an `upgrade` that reads the released `clicks`.
const COUNTER: &str = "component Counter {
    sync var clicks = 0

    upgrade(old) {
        if let before = old.clicks { clicks = before }
    }

    on use(by: Player) {
        clicks += 1
    }
}
";

fn rename(c: &mut Client, u: &str, pos: Value, new: &str) -> Value {
    let r = c.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": u }, "position": pos, "newName": new }),
    );
    if let Some(changes) = r["result"]["changes"].as_object() {
        for (file, edits) in changes.clone() {
            c.apply(&file, edits.as_array().unwrap());
        }
    }
    r
}

#[test]
fn an_upgrades_old_var_keeps_the_released_name() {
    let Some(engine) = engine() else { return };
    let dir = folder("rename-upgrade");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    write(&m, "scripts/counter.pta", COUNTER);
    // A release saved `clicks` (and a `best` since dropped): what the upgrade reads.
    write(
        &m,
        ".patina/shapes.txt",
        "counter--public 1 clicks:int,best:int I64;I64\n",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let script = c.open(&m.join("scripts/counter.pta"));
    // The screen that binds `clicks`, which the rename follows into.
    c.open(&m.join("assets/ui/hud/counter.ui.ron"));
    let d = c.diagnostics_until(&script, |d| errors(d).is_empty());
    assert!(errors(&d).is_empty(), "{d:#?}");

    let at = c.pos(&script, "clicks += 1", 0, 2);
    let r = rename(&mut c, &script, at, "taps");
    assert!(r["error"].is_null(), "{r:#}");
    let s = c.text(&script).to_string();
    assert!(s.contains("    sync var taps = 0 was clicks\n"), "{s}");
    // The upgrade's write is the var's new name; its read of the released shape
    // keeps the name the release had.
    assert!(
        s.contains("        if let before = old.clicks { taps = before }\n"),
        "{s}"
    );
    assert!(s.contains("        taps += 1\n"), "{s}");
    let d = c.diagnostics_until(&script, |d| errors(d).is_empty());
    assert!(errors(&d).is_empty(), "{d:#?}");
    assert_eq!(c.stop(), 0);
}
