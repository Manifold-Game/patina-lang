//! `patina lsp` over stdio, milestone 2 (spec `specs/tools-lsp.md`): completion and
//! signature help, go to definition into the host's prelude and a dependency, hover
//! and definition in data and screen files, the quick fixes that add missing arms
//! (O1) and `sync` (C5), and a long session's types collected.

mod lsp_support;
use lsp_support::*;

use serde_json::{Value, json};

/// The door, with `before` replaced by `after` in `file` (open in the client).
fn edit(c: &mut Client, u: &str, before: &str, after: &str) {
    let text = c.text(u).replacen(before, after, 1);
    assert_ne!(text, c.text(u), "`{before}` is in {u}");
    c.change(u, &text);
}

/// The position just after the first `needle`.
fn after(c: &Client, u: &str, needle: &str) -> Value {
    c.pos(u, needle, 0, needle.len())
}

#[test]
fn completion_offers_members_cases_keys_events_and_names() {
    let Some(engine) = engine() else { return };
    let dir = folder("complete");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    c.drain();
    let original = c.text(&door).to_string();

    // A player's members: the host's on a player and on an entity.
    edit(
        &mut c,
        &door,
        "        if player.inventory",
        "        player.\n        if player.inventory",
    );
    let at = after(&c, &door, "        player.");
    let got = labels(&c.completion(&door, at));
    for want in ["inventory", "tell", "has_tag", "tags"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    // What a member is: its signature and its doc.
    let items = c.completion(&door, after(&c, &door, "        player."));
    let tell = items.iter().find(|i| i["label"] == "tell").unwrap();
    assert!(
        tell["detail"]
            .as_str()
            .unwrap()
            .contains("fn Player.tell(message: text, as: Style = .chat, for: time? = none)"),
        "{tell:#}"
    );
    assert!(
        tell["documentation"]["value"]
            .as_str()
            .unwrap()
            .contains("Show the player a message"),
        "{tell:#}"
    );

    // A chain: the inventory's.
    edit(
        &mut c,
        &door,
        "        player.\n",
        "        player.inventory.\n",
    );
    let got = labels(&c.completion(&door, after(&c, &door, "        player.inventory.")));
    assert!(got.contains(&"has".to_string()), "{got:?}");
    assert!(
        !got.contains(&"tell".to_string()),
        "a player's, not an inventory's: {got:?}"
    );

    // A needed component's members: its vars and functions.
    edit(
        &mut c,
        &door,
        "        player.inventory.\n",
        "        hinge.\n",
    );
    let got = labels(&c.completion(&door, after(&c, &door, "        hinge.")));
    for want in ["toggle", "set_open", "open"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }

    // Names in scope: the handler's parameter, the component's members, the host's.
    edit(&mut c, &door, "        hinge.\n", "        ke\n");
    let got = labels(&c.completion(&door, after(&c, &door, "        ke")));
    for want in ["key", "hinge", "player", "play_sound", "LockedDoor"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }

    // Asset keys, of the kind the argument takes.
    c.change(&door, &original);
    edit(&mut c, &door, "inventory.has(key)", "inventory.has(@base:)");
    let got = labels(&c.completion(&door, after(&c, &door, "has(@base:")));
    assert!(got.contains(&"base:brass_key".to_string()), "{got:?}");
    assert!(
        !got.contains(&"base:door_creak".to_string()),
        "a sound is no item: {got:?}"
    );

    // Events after `on`: the host's, and the needed hinge's.
    c.change(&door, &original);
    edit(
        &mut c,
        &door,
        "    on use(other) {",
        "    on \n\n    on use(other) {",
    );
    let got = labels(&c.completion(&door, after(&c, &door, "    on ")));
    for want in ["use", "touch", "hinge.opened", "hinge.closed"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    c.change(&door, &original);

    // An enum's cases after its name.
    edit(&mut c, &hinge, "let axis = Axis.yaw", "let axis = Axis.");
    let got = labels(&c.completion(&hinge, after(&c, &hinge, "Axis.")));
    assert_eq!(got, ["yaw", "pitch", "roll"]);
    edit(&mut c, &hinge, "let axis = Axis.", "let axis = Axis.yaw");

    // A case where the argument's type is known: `ease:` takes an `Ease`.
    edit(&mut c, &hinge, "ease: easing,", "ease: .,");
    let got = labels(&c.completion(&hinge, after(&c, &hinge, "ease: .")));
    assert!(got.contains(&"out_back".to_string()), "{got:?}");
    edit(&mut c, &hinge, "ease: .,", "ease: easing,");

    // A case in a match arm: the matched value's type's.
    edit(
        &mut c,
        &hinge,
        "    pub fn toggle() {",
        "    fn spin(a: Axis) {\n        match a {\n            .\n        }\n    }\n\n    pub fn toggle() {",
    );
    let got = labels(&c.completion(
        &hinge,
        after(&c, &hinge, "        match a {\n            ."),
    ));
    assert_eq!(got, ["yaw", "pitch", "roll"]);

    // Nothing in a comment.
    let got = c.completion(&door, after(&c, &door, "// A door"));
    assert!(got.is_empty(), "{got:?}");
    assert_eq!(c.stop(), 0);
}

#[test]
fn signature_help_shows_the_call_and_the_argument_being_written() {
    let Some(engine) = engine() else { return };
    let dir = folder("signature");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    c.drain();
    // A host member, its argument found by its label.
    let s = c.signature(&hinge, after(&c, &hinge, "            to: "));
    let label = s["signatures"][0]["label"].as_str().unwrap();
    assert_eq!(
        label, "fn Part.turn(axis: Axis, to: angle, over: time, ease: Ease = .linear)",
        "{s:#}"
    );
    assert_eq!(s["activeParameter"], 1, "{s:#}");
    assert_eq!(s["signatures"][0]["parameters"][1]["label"], "to: angle");
    // By position, before any label.
    let s = c.signature(&hinge, after(&c, &hinge, "pivot.turn(\n            "));
    assert_eq!(s["activeParameter"], 0, "{s:#}");
    // The component's own function.
    edit(&mut c, &hinge, "set_open(!open)", "set_open(");
    let s = c.signature(&hinge, after(&c, &hinge, "set_open("));
    assert_eq!(
        s["signatures"][0]["label"], "fn Hinge.set_open(opening: bool)",
        "{s:#}"
    );
    // Outside a call: none.
    let s = c.signature(&hinge, after(&c, &hinge, "var open"));
    assert_eq!(s, Value::Null);
    assert_eq!(c.stop(), 0);
}

/// The standard library's string operations (C02) complete on a string, with the
/// signature and words hover shows, and a call to one shows its argument.
#[test]
fn a_strings_operations_complete_and_show_their_call() {
    let Some(engine) = engine() else { return };
    let dir = folder("strings");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    c.drain();
    edit(
        &mut c,
        &door,
        "        if player.inventory",
        "        let word = \"door\"\n        word.\n        if player.inventory",
    );
    let items = c.completion(&door, after(&c, &door, "        word."));
    let got = labels(&items);
    for want in [
        "length",
        "trimmed",
        "starts_with",
        "after",
        "split",
        "first",
    ] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    assert!(
        !got.contains(&"tell".to_string()),
        "a string's, not a player's: {got:?}"
    );
    let split = items.iter().find(|i| i["label"] == "split").unwrap();
    assert_eq!(
        split["detail"], "fn string.split(by: string) -> [string]",
        "{split:#}"
    );
    assert!(
        split["documentation"]["value"]
            .as_str()
            .unwrap()
            .contains("pieces"),
        "{split:#}"
    );
    let length = items.iter().find(|i| i["label"] == "length").unwrap();
    assert_eq!(length["detail"], "let string.length: int", "{length:#}");

    // A call: its argument, by label and by position.
    edit(
        &mut c,
        &door,
        "        word.\n",
        "        let parts = word.split(by: \n",
    );
    let s = c.signature(&door, after(&c, &door, "word.split(by: "));
    assert_eq!(
        s["signatures"][0]["label"], "fn string.split(by: string) -> [string]",
        "{s:#}"
    );
    assert_eq!(s["signatures"][0]["parameters"][0]["label"], "by: string");
    assert_eq!(s["activeParameter"], 0, "{s:#}");
    edit(
        &mut c,
        &door,
        "        let parts = word.split(by: \n",
        "        let head = word.first(\n",
    );
    let s = c.signature(&door, after(&c, &door, "word.first("));
    assert_eq!(
        s["signatures"][0]["label"], "fn string.first(n: int) -> string",
        "{s:#}"
    );
    assert_eq!(s["signatures"][0]["parameters"][0]["label"], "n: int");
    // A property is no call.
    edit(
        &mut c,
        &door,
        "        let head = word.first(\n",
        "        let n = word.length(\n",
    );
    let s = c.signature(&door, after(&c, &door, "word.length("));
    assert_eq!(s, Value::Null, "{s:#}");
    assert_eq!(c.stop(), 0);
}

#[test]
fn definition_reaches_the_host_prelude_and_a_dependency() {
    let Some(engine) = engine() else { return };
    let dir = folder("outside");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    c.drain();
    // A host member: its declaration in the host's prelude, a file the editor opens
    // and does not change.
    let loc = c.definition(&door, c.pos(&door, "tell(", 0, 1));
    let (path, said) = at_location(&loc);
    assert_eq!(said, "tell", "{loc:#}");
    assert_eq!(path.file_name().unwrap(), "manifold.pta");
    let prelude = std::fs::read_to_string(&path).unwrap();
    let line = prelude
        .lines()
        .nth(loc["range"]["start"]["line"].as_u64().unwrap() as usize)
        .unwrap();
    assert!(line.starts_with("host fn Player.tell("), "{line}");
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    // The event a handler hears.
    let loc = c.definition(&door, c.pos(&door, "on use(player", 0, 4));
    let (_, said) = at_location(&loc);
    assert_eq!(said, "use", "{loc:#}");
    // A host enum's case.
    let loc = c.definition(&hinge, c.pos(&hinge, "Axis.yaw", 0, 6));
    let (_, said) = at_location(&loc);
    assert_eq!(said, "yaw", "{loc:#}");
    c.stop();

    // A dependency's function: in the dependency's own folder (base-items', given
    // with the mod).
    let dir = folder("outside-dep");
    let q = questbook(&dir);
    let mut c = Client::start(Some(&engine), questbook_options());
    let rewards = c.open(&q.join("scripts/rewards.pta"));
    c.drain();
    let loc = c.definition(&rewards, c.pos(&rewards, "earn(", 0, 2));
    let (path, said) = at_location(&loc);
    assert_eq!(said, "earn", "{loc:#}");
    assert!(
        path.ends_with("base-items/scripts/coins.pta"),
        "{}",
        path.display()
    );
    assert_eq!(c.stop(), 0);
}

#[test]
fn data_and_screen_files_hover_and_go_to_their_declarations() {
    let Some(engine) = engine() else { return };
    let dir = folder("data-files");
    let q = questbook(&dir);
    let mut c = Client::start(Some(&engine), questbook_options());
    let chapter = c.open(&q.join("data/quests/harvest.ron"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    // A field: its struct's, with its type; its declaration in the script.
    let at = c.pos(&chapter, "title:", 0, 2);
    let h = c.hover(&chapter, at.clone());
    assert!(md(&h).contains("Chapter.title: text"), "{h:#}");
    let (path, said) = at_location(&c.definition(&chapter, at));
    assert_eq!(
        (path.file_name().unwrap().to_str().unwrap(), said.as_str()),
        ("quests.pta", "title")
    );
    // A field nested in a record of a list: the quest's map place.
    let h = c.hover(&chapter, c.pos(&chapter, "(x: 0", 0, 1));
    assert!(md(&h).contains("MapAt.x: int"), "{h:#}");
    // A record named for the struct that fills a trait's field (not the file's
    // opening comment, which names it first).
    let at = c.pos(&chapter, "Collect(item", 0, 2);
    let h = c.hover(&chapter, at.clone());
    assert!(md(&h).contains("struct Collect"), "{h:#}");
    let (path, said) = at_location(&c.definition(&chapter, at));
    assert_eq!(
        (path.file_name().unwrap().to_str().unwrap(), said.as_str()),
        ("tasks.pta", "Collect")
    );
    // An asset key: its kind, and whether the catalog has it.
    let h = c.hover(&chapter, c.pos(&chapter, "base:wheat_seeds", 0, 3));
    assert!(md(&h).contains("A `item` the catalog has"), "{h:#}");
    c.stop();

    // A screen's binding: the var it shows.
    let dir = folder("screen-files");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let screen = c.open(&m.join("assets/ui/hud/counter.ui.ron"));
    c.drain();
    let at = c.pos(&screen, "counter.clicks", 0, 10);
    let h = c.hover(&screen, at.clone());
    assert!(md(&h).contains("Counter.sync var clicks: int"), "{h:#}");
    let (path, said) = at_location(&c.definition(&screen, at));
    assert_eq!(
        (path.file_name().unwrap().to_str().unwrap(), said.as_str()),
        ("counter.pta", "clicks")
    );
    assert_eq!(c.stop(), 0);
}

/// The first code action titled `title` at the first error with `code`, applied:
/// its edits in each file the client has open.
fn apply_fix(c: &mut Client, u: &str, code: &str, title: &str) {
    let diags = c.diagnostics_until(u, |d| d.iter().any(|x| x["code"] == code));
    let d = diags.iter().find(|x| x["code"] == code).unwrap().clone();
    let actions = c.request(
        "textDocument/codeAction",
        json!({ "textDocument": { "uri": u }, "range": d["range"], "context": { "diagnostics": [d] } }),
    )["result"]
        .clone();
    let action = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["title"] == title)
        .unwrap_or_else(|| panic!("no `{title}` among {actions:#}"))
        .clone();
    for (file, edits) in action["edit"]["changes"].as_object().unwrap() {
        c.apply(file, edits.as_array().unwrap());
    }
}

#[test]
fn the_quick_fixes_add_missing_arms_and_sync() {
    let Some(engine) = engine() else { return };
    let dir = folder("fixes");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    c.drain();
    // A match that misses cases: the fix adds an arm for each, doing nothing yet
    // [O1].
    edit(
        &mut c,
        &hinge,
        "    pub fn toggle() {",
        "    fn spin(a: Axis) {\n        match a {\n            .yaw => play_sound(sound)\n        }\n    }\n\n    pub fn toggle() {",
    );
    apply_fix(&mut c, &hinge, "P0712", "Add the missing arms");
    assert!(
        c.text(&hinge).contains(
            "        match a {\n            .yaw => play_sound(sound)\n            .pitch => {}\n            .roll => {}\n        }\n"
        ),
        "{}",
        c.text(&hinge)
    );
    let d = c.diagnostics(&hinge);
    assert!(errors(&d).is_empty(), "{d:#?}");
    // A match on a value with no fixed cases: the fix adds `else`.
    edit(
        &mut c,
        &hinge,
        "    fn spin(a: Axis) {\n        match a {",
        "    fn spin(a: Axis) {\n        let n = 3\n        match n {\n            1 => play_sound(sound)\n        }\n        match a {",
    );
    apply_fix(&mut c, &hinge, "P0712", "Add `else => {}`");
    assert!(
        c.text(&hinge)
            .contains("            1 => play_sound(sound)\n            else => {}\n"),
        "{}",
        c.text(&hinge)
    );
    let d = c.diagnostics(&hinge);
    assert!(errors(&d).is_empty(), "{d:#?}");
    c.stop();

    // A screen bound to a var that isn't `sync`: the fix adds `sync` in the script
    // [C5].
    let dir = folder("fix-sync");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let script = c.open(&m.join("scripts/counter.pta"));
    let screen = c.open(&m.join("assets/ui/hud/counter.ui.ron"));
    c.drain();
    edit(
        &mut c,
        &script,
        "    sync var clicks = 0",
        "    var clicks = 0",
    );
    apply_fix(&mut c, &screen, "P0603", "Add `sync` to `Counter.clicks`");
    assert!(
        c.text(&script).contains("    sync var clicks = 0\n"),
        "{}",
        c.text(&script)
    );
    let d = c.diagnostics_until(&screen, |d| d.is_empty());
    assert!(d.is_empty());
    assert_eq!(c.stop(), 0);
}

#[test]
fn a_long_session_collects_its_types_and_goes_on() {
    let Some(engine) = engine() else { return };
    let dir = folder("collect");
    let q = questbook(&dir);
    // A low bar, so that a few dozen edits reach it.
    let mut options = questbook_options();
    options["collectTypesAt"] = json!(64);
    let mut c = Client::start(Some(&engine), options);
    let quests = c.open(&q.join("scripts/quests.pta"));
    let d = c.diagnostics(&quests);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let original = c.text(&quests).to_string();
    // Each edit to a struct's declaration interns its shape anew, and the shapes
    // of the structs that hold it.
    let mut collected = 0;
    for i in 0..400 {
        if collected >= 2 {
            break;
        }
        let text = original.replace(
            "    y: int\n}",
            &format!("    y: int\n    z{i}: int = 0\n}}"),
        );
        c.change(&quests, &text);
        let d = c.diagnostics(&quests);
        assert!(errors(&d).is_empty(), "edit {i}: {d:#?}");
        if c.pending_log("collected the compiler's types") {
            collected += 1;
        }
    }
    assert!(collected >= 2, "collected {collected} times in 400 edits");
    // After it: the same answers as before.
    c.change(&quests, &original);
    let d = c.diagnostics(&quests);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let h = c.hover(&quests, c.pos(&quests, "at: MapAt", 0, 5));
    assert!(
        h["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("struct MapAt"),
        "{h:#}"
    );
    assert_eq!(c.stop(), 0);
}

/// Rung 16's editor code in the editor [E1, E6]: a brush's settings hover as its Tool
/// Options (a range as the type, the unit an angle shows in), a brush and a gizmo say
/// what they are, completion offers a brush's own members, event and sandbox and none
/// of them in a component, and formatting spaces a range type.
#[test]
fn a_brushs_settings_hover_as_options_and_its_members_complete() {
    let Some(engine) = engine() else { return };
    let dir = folder("brushes");
    let m = example_mod(&dir, "10-scatter-brush");
    // The gizmo's component, from the door's example.
    for f in ["hinge.pta", "locked_door.pta"] {
        write(
            &m,
            &format!("scripts/{f}"),
            &read(&format!("examples/scripts/01-door/{f}")),
        );
    }
    let mut c = Client::start(Some(&engine), json!({}));
    let strata = c.open(&m.join("scripts/strata.pta"));
    let trees = c.open(&m.join("scripts/scatter_trees.pta"));
    let gizmo = c.open(&m.join("scripts/hinge_gizmo.pta"));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    c.drain();
    for u in [&strata, &trees, &gizmo] {
        let d = c.diagnostics(u);
        assert!(errors(&d).is_empty(), "{u}: {d:#?}");
    }
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // A setting with a range: the range is its type; its tooltip; the option it is.
    let at = c.pos(&trees, "density: 0.0", 0, 1);
    let h = md(&c.hover(&trees, at));
    assert!(h.contains("let density: 0.0..0.2 = 0.02"), "{h}");
    assert!(h.contains("trees per square metre"), "{h}");
    assert!(
        h.contains(
            "An option of the brush, in the editor's Tool Options: a slider over `0.0..0.2`"
        ),
        "{h}"
    );
    // Where the code reads it, the same.
    let at = c.pos(&trees, "density: density", 0, 10);
    let h = md(&c.hover(&trees, at));
    assert!(h.contains("let density: 0.0..0.2 = 0.02"), "{h}");
    // An angle option shows in degrees in Tool Options.
    let at = c.pos(&trees, "> max_slope", 0, 3);
    let h = md(&c.hover(&trees, at));
    assert!(h.contains("let max_slope: angle = 30deg"), "{h}");
    assert!(h.contains("shown in degrees (°)"), "{h}");
    // A whole-number range, in a `cell` brush.
    let at = c.pos(&strata, "div thickness", 0, 5);
    let h = md(&c.hover(&strata, at));
    assert!(h.contains("let thickness: 1..8 = 3"), "{h}");
    // A brush and a gizmo say what they are and where they run.
    let at = c.pos(&trees, "brush ScatterTrees", 0, 7);
    let h = md(&c.hover(&trees, at));
    assert!(h.starts_with("```patina\nbrush ScatterTrees\n```"), "{h}");
    assert!(h.contains("never in a player's game"), "{h}");
    let at = c.pos(&gizmo, "gizmo for Hinge", 0, 11);
    let h = md(&c.hover(&gizmo, at));
    assert!(h.starts_with("```patina\ngizmo for Hinge\n```"), "{h}");
    // A gizmo reads its component's settings by their bare names.
    let at = c.pos(&gizmo, "to: open_angle", 0, 5);
    let h = md(&c.hover(&gizmo, at));
    assert!(h.contains("let open_angle: angle = 90deg"), "{h}");

    // A stroke's area and the stroke's own members.
    let original = c.text(&trees).to_string();
    edit(
        &mut c,
        &trees,
        "            let tree = random(from: trees)",
        "            area.\n            let tree = random(from: trees)",
    );
    let got = labels(&c.completion(&trees, after(&c, &trees, "            area.")));
    for want in ["scatter", "cells", "contains"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    edit(&mut c, &trees, "            area.\n", "            edit.\n");
    let got = labels(&c.completion(&trees, after(&c, &trees, "            edit.")));
    for want in ["set", "place", "clear", "get"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    // The world as the editor's sandbox has it: reads before the stroke, no changes.
    edit(
        &mut c,
        &trees,
        "            edit.\n",
        "            world.\n",
    );
    let got = labels(&c.completion(&trees, after(&c, &trees, "            world.")));
    for want in ["surface_at", "block_at"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    for refused in ["set_block", "spawn", "tell"] {
        assert!(
            !got.contains(&refused.to_string()),
            "`{refused}` among {got:?}"
        );
    }
    // Names: the stroke and the brush's settings; no gizmo's handles.
    edit(&mut c, &trees, "            world.\n", "            ed\n");
    let got = labels(&c.completion(&trees, after(&c, &trees, "            ed")));
    for want in ["edit", "density", "trees", "world"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    assert!(!got.contains(&"handle".to_string()), "{got:?}");
    // Events: a brush hears `stroke` alone.
    c.change(&trees, &original);
    edit(
        &mut c,
        &trees,
        "    on stroke(area: BrushArea) {",
        "    on \n\n    on stroke(area: BrushArea) {",
    );
    let got = labels(&c.completion(&trees, after(&c, &trees, "    on ")));
    assert_eq!(got, ["stroke"]);
    c.change(&trees, &original);

    // A component is offered none of it: no stroke, no editor event, no surface.
    let door_text = c.text(&door).to_string();
    edit(
        &mut c,
        &door,
        "        if player.inventory",
        "        world.\n        if player.inventory",
    );
    let got = labels(&c.completion(&door, after(&c, &door, "        world.")));
    assert!(got.contains(&"block_at".to_string()), "{got:?}");
    assert!(!got.contains(&"surface_at".to_string()), "{got:?}");
    edit(&mut c, &door, "        world.\n", "        ed\n");
    let got = labels(&c.completion(&door, after(&c, &door, "        ed")));
    for refused in ["edit", "handle"] {
        assert!(
            !got.contains(&refused.to_string()),
            "`{refused}` among {got:?}"
        );
    }
    c.change(&door, &door_text);
    edit(
        &mut c,
        &door,
        "    on use(other) {",
        "    on \n\n    on use(other) {",
    );
    let got = labels(&c.completion(&door, after(&c, &door, "    on ")));
    assert!(got.contains(&"use".to_string()), "{got:?}");
    for refused in ["stroke", "draw"] {
        assert!(
            !got.contains(&refused.to_string()),
            "`{refused}` among {got:?}"
        );
    }
    c.change(&door, &door_text);

    // Formatting: a range type's `..` touches its ends.
    let text = c.text(&strata).to_string();
    let messy = text
        .replace("thickness: 1..8 = 3", "thickness:1 .. 8=3")
        .replace("brush Strata {", "brush  Strata{");
    assert_ne!(messy, text);
    c.change(&strata, &messy);
    let edits = c.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": strata }, "options": { "tabSize": 4, "insertSpaces": true } }),
    )["result"]
        .clone();
    let edits = edits.as_array().unwrap().clone();
    c.apply(&strata, &edits);
    assert_eq!(c.text(&strata), text);
    assert_eq!(c.stop(), 0);
}

/// lang-core-2's lists and maps [T3, A5]: what a list and a map are asked, and how a
/// `var` one changes, complete with their signatures and hover with their words; a
/// list's item by its place and a map's default say what they give.
#[test]
fn a_lists_and_a_maps_operations_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("lists-maps");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    edit(
        &mut c,
        &door,
        "        if player.inventory",
        "        var queue: [int] = [5, 8, 12]\n        var seen: [string: int] = [:]\n        seen[\"a\"] = 1\n        queue.insert(4, at: 0)\n        let sorted = queue.sort_by(x => -x)\n        let second = queue[1]\n        seen[\"b\", or: 0] += 1\n        let tally = seen[\"c\", or: 0]\n        let names = seen.keys\n        if player.inventory",
    );
    let d = c.diagnostics(&door);
    assert!(errors(&d).is_empty(), "{d:#?}");

    // Hover: an operation's signature and words.
    let at = c.pos(&door, "queue.sort_by", 0, 8);
    let h = md(&c.hover(&door, at));
    assert!(
        h.contains("fn [int].sort_by(key: (int) -> K) -> [int]"),
        "{h}"
    );
    assert!(h.contains("least first"), "{h}");
    let at = c.pos(&door, "queue.insert", 0, 8);
    let h = md(&c.hover(&door, at));
    assert!(h.contains("fn [int].insert(x: int, at: int)"), "{h}");
    assert!(h.contains("fails the run"), "{h}");
    let at = c.pos(&door, "queue[1]", 0, 8);
    let h = md(&c.hover(&door, at));
    assert!(h.contains("[int][i]: int?"), "{h}");
    assert!(h.contains("counted from 0"), "{h}");
    let at = c.pos(&door, "seen[\"c\", or: 0]", 0, 16);
    let h = md(&c.hover(&door, at));
    assert!(h.contains("[string: int][key, or: x]: int"), "{h}");
    let at = c.pos(&door, "seen.keys", 0, 6);
    let h = md(&c.hover(&door, at));
    assert!(h.contains("let [string: int].keys: [string]"), "{h}");

    // Completion: a list's operations and changes, then a map's.
    edit(
        &mut c,
        &door,
        "        let names = seen.keys\n",
        "        let names = seen.keys\n        queue.\n",
    );
    let items = c.completion(&door, after(&c, &door, "        queue."));
    let got = labels(&items);
    for want in [
        "count", "first", "last", "max_by", "filter", "contains", "sort_by", "map", "add",
        "insert", "remove",
    ] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    let remove = items.iter().find(|i| i["label"] == "remove").unwrap();
    assert_eq!(
        remove["detail"], "fn [int].remove(at: int) -> int?",
        "{remove:#}"
    );
    edit(&mut c, &door, "        queue.\n", "        seen.\n");
    let items = c.completion(&door, after(&c, &door, "        seen."));
    let got = labels(&items);
    for want in ["count", "keys", "values", "contains", "remove"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    assert!(
        !got.contains(&"sort_by".to_string()),
        "a map's, not a list's: {got:?}"
    );
    let values = items.iter().find(|i| i["label"] == "values").unwrap();
    assert_eq!(
        values["detail"], "let [string: int].values: [int]",
        "{values:#}"
    );
    assert_eq!(c.stop(), 0);
}

/// Rung 18's gizmo as built [E5]: it is offered its component's settings, not its
/// vars (P0959) nor a setting that names an asset (P0969), and its sandbox's reads.
#[test]
fn a_gizmo_is_offered_its_settings_not_its_state() {
    let Some(engine) = engine() else { return };
    let dir = folder("gizmo-names");
    let m = example_mod(&dir, "10-scatter-brush");
    for f in ["hinge.pta", "locked_door.pta"] {
        write(
            &m,
            &format!("scripts/{f}"),
            &read(&format!("examples/scripts/01-door/{f}")),
        );
    }
    let mut c = Client::start(Some(&engine), json!({}));
    let gizmo = c.open(&m.join("scripts/hinge_gizmo.pta"));
    c.drain();
    let d = c.diagnostics(&gizmo);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let hover = c.hover(&gizmo, c.pos(&gizmo, "gizmo for Hinge", 0, 11));
    let h = hover["contents"]["value"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(h.contains("not its vars"), "{h}");
    edit(
        &mut c,
        &gizmo,
        "        let at = pivot.position",
        "        o\n        let at = pivot.position",
    );
    let got = labels(&c.completion(&gizmo, after(&c, &gizmo, "        o")));
    for want in ["open_angle", "pivot", "axis", "duration", "handle", "draw"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    for refused in ["open", "sound", "edit"] {
        assert!(
            !got.contains(&refused.to_string()),
            "`{refused}` among {got:?}"
        );
    }
    assert_eq!(c.stop(), 0);
}

/// blocks-1's names as built [B1, B3, B6, B7]: a block hears its placement, its break
/// and its neighbours by their short names, and nothing an entity hears; a block read
/// `as:` a type completes and hovers its definition's properties; `world.block_at`
/// shows both its forms and `as: @` offers block types; the new world calls show
/// their defaults, and the binding `block_as` is never offered by that name.
#[test]
fn a_blocks_events_and_a_block_read_as_a_type_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("blocks-1-names");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let w = c.open(&m.join("scripts/watcher.pta"));
    c.drain();
    let d = c.diagnostics(&w);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let original = c.text(&w).to_string();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // Hover: a property of a block read as a type, the read, and a drop.
    let h = md(&c.hover(&w, c.pos(&w, "bloom.stage", 0, 8)));
    assert!(h.contains("let @patina-crops:nightbloom.stage: int"), "{h}");
    assert!(h.contains("from 0 to 4"), "{h}");
    let h = md(&c.hover(&w, c.pos(&w, "world.block_at(at, as:", 0, 8)));
    assert!(
        h.contains("fn World.block_at(at: BlockPos, as: Block)"),
        "{h}"
    );
    let h = md(&c.hover(&w, c.pos(&w, "world.drop", 0, 8)));
    assert!(
        h.contains("fn World.drop(stack: ItemStack, at: BlockPos)"),
        "{h}"
    );

    // Events after `on`: a block's, by their short names.
    edit(&mut c, &w, "    on broken {", "    on \n\n    on broken {");
    let got = labels(&c.completion(&w, after(&c, &w, "    on ")));
    for want in ["placed", "broken", "neighbour_changed", "use", "catch_up"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    for refused in ["touch", "given", "Block.placed", "brain.activity_changed"] {
        assert!(
            !got.contains(&refused.to_string()),
            "`{refused}` among {got:?}"
        );
    }

    // A block read as a type: its definition's properties.
    c.change(&w, &original);
    edit(
        &mut c,
        &w,
        "            if bloom.stage == 0",
        "            bloom.\n            if bloom.stage == 0",
    );
    let items = c.completion(&w, after(&c, &w, "            bloom."));
    let stage = items.iter().find(|i| i["label"] == "stage");
    let stage = stage.unwrap_or_else(|| panic!("{items:#?}"));
    assert_eq!(
        stage["detail"], "let @patina-crops:nightbloom.stage: int",
        "{stage:#}"
    );

    // The world's calls: the new ones with their defaults, `block_as` not by that name.
    edit(&mut c, &w, "            bloom.\n", "            world.\n");
    let items = c.completion(&w, after(&c, &w, "            world."));
    let got = labels(&items);
    for want in ["can_edit", "break_block", "drop", "block_at"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    assert!(!got.contains(&"block_as".to_string()), "{got:?}");
    let detail = |name: &str| {
        items
            .iter()
            .find(|i| i["label"] == name)
            .map(|i| i["detail"].clone())
    };
    assert_eq!(
        detail("can_edit").unwrap(),
        "fn World.can_edit(at: BlockPos, by: Player? = none) -> bool"
    );
    assert_eq!(
        detail("break_block").unwrap(),
        "fn World.break_block(at: BlockPos, drops: bool = true) fails EditError"
    );

    // `world.block_at`'s two forms: `as:` picks the second, whose `@` is a block type.
    edit(
        &mut c,
        &w,
        "            world.\n",
        "            let x = world.block_at(at, as: @patina-crops:)\n",
    );
    let s = c.signature(&w, after(&c, &w, "world.block_at(at, as: "));
    assert_eq!(
        s["signatures"][0]["label"], "fn World.block_at(at: BlockPos) -> Block?",
        "{s:#}"
    );
    assert_eq!(
        s["signatures"][1]["label"], "fn World.block_at(at: BlockPos, as: Block) -> Block?",
        "{s:#}"
    );
    assert_eq!(s["activeSignature"], 1, "{s:#}");
    assert_eq!(s["activeParameter"], 1, "{s:#}");
    let got = labels(&c.completion(&w, after(&c, &w, "as: @patina-crops:")));
    assert!(
        got.contains(&"patina-crops:nightbloom".to_string()),
        "{got:?}"
    );
    assert!(
        !got.contains(&"patina-crops:night_petal".to_string()),
        "an item is no block: {got:?}"
    );
    assert_eq!(c.stop(), 0);
}

/// creatures-1's names as built [H6, H7]: a brain's members (`keep_awake` is set,
/// never read: `host set`), and its events heard through the component's
/// `needs brain: Brain`, never by the prelude's `Brain.` name.
#[test]
fn a_brains_members_and_events_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("creatures-1-names");
    let m = dir.join("patina-magpie");
    copy_test_mod("patina-magpie", &m);
    let mut c = Client::start(Some(&engine), magpie_options());
    let p = c.open(&m.join("scripts/magpie.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    edit(
        &mut c,
        &p,
        "    event hid(kind: Item)",
        "    on brain.activity_changed(from: Activity?, to: Activity?) {\n        if brain.activity == @patina-magpie:steal {\n            brain.keep_awake = true\n        }\n    }\n\n    event hid(kind: Item)",
    );
    let d = c.diagnostics(&p);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let original = c.text(&p).to_string();

    // Hover: the member set and never read, a member read, the event.
    let h = md(&c.hover(&p, c.pos(&p, "brain.keep_awake", 0, 8)));
    assert!(h.contains("set Brain.keep_awake: bool"), "{h}");
    let h = md(&c.hover(&p, c.pos(&p, "brain.activity ==", 0, 8)));
    assert!(h.contains("let Brain.activity: Activity?"), "{h}");
    let h = md(&c.hover(&p, c.pos(&p, "brain.activity_changed", 0, 8)));
    assert!(
        h.contains("event Brain.activity_changed(from: Activity?, to: Activity?)"),
        "{h}"
    );

    // Events after `on`: the brain's through the need, the entity's, no block's.
    edit(
        &mut c,
        &p,
        "    event hid(kind: Item)",
        "    on \n\n    event hid(kind: Item)",
    );
    let got = labels(&c.completion(&p, after(&c, &p, "    on ")));
    for want in [
        "brain.activity_changed",
        "brain.target_changed",
        "given",
        "use",
    ] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    for refused in [
        "Brain.activity_changed",
        "PathFollower.arrived",
        "placed",
        "Block.placed",
    ] {
        assert!(
            !got.contains(&refused.to_string()),
            "`{refused}` among {got:?}"
        );
    }

    // A brain's members: read, set, and the memories.
    c.change(&p, &original);
    edit(
        &mut c,
        &p,
        "        nest.put_or_drop(stack)",
        "        brain.\n        nest.put_or_drop(stack)",
    );
    let items = c.completion(&p, after(&c, &p, "        brain."));
    let got = labels(&items);
    for want in [
        "activity",
        "target",
        "keep_awake",
        "remember",
        "recall",
        "forget",
    ] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    let keep = items.iter().find(|i| i["label"] == "keep_awake").unwrap();
    assert_eq!(keep["detail"], "set Brain.keep_awake: bool", "{keep:#}");
    let target = items.iter().find(|i| i["label"] == "target").unwrap();
    assert_eq!(target["detail"], "let Brain.target: Entity?", "{target:#}");
    assert_eq!(c.stop(), 0);
}

/// Batch H's names as built [P5, P6, C5, A7; items-screens-1, reach-1]: a screen
/// opened, closed and asked of a player, and its close heard after `on`; a trace; the
/// engine's damage, healing and effects on an entity; and in client code, words drawn,
/// the camera and its shake, particles and a request sent. Each completes where it is
/// written and hovers with its defaults.
#[test]
fn screens_traces_damage_and_client_looks_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("batch-h-names");
    let m = dir.join("patina-screens");
    copy_test_mod("patina-screens", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let b = c.open(&m.join("scripts/book.pta"));
    c.drain();
    let d = c.diagnostics(&b);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let original = c.text(&b).to_string();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // Hover: a screen opened, a trace.
    let h = md(&c.hover(&b, c.pos(&b, "p.open_screen", 0, 4)));
    assert!(
        h.contains("fn Player.open_screen(screen: Screen, on: Entity? = none)"),
        "{h}"
    );
    let h = md(&c.hover(&b, c.pos(&b, "world.trace", 0, 8)));
    assert!(
        h.contains("fn World.trace(from: Vec3, to: Vec3, hits: Hits = .anything) -> Hit?"),
        "{h}"
    );

    // Events after `on`: a screen's close among the entity's.
    edit(
        &mut c,
        &b,
        "    on screen_closed(",
        "    on \n\n    on screen_closed(",
    );
    let got = labels(&c.completion(&b, after(&c, &b, "    on ")));
    for want in ["screen_closed", "press", "release", "use"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }

    // A player's screens, the world's trace and screens, an entity's damage.
    c.change(&b, &original);
    edit(
        &mut c,
        &b,
        "                opens += 1",
        "                p.\n                opens += 1",
    );
    let got = labels(&c.completion(&b, after(&c, &b, "                p.")));
    for want in ["open_screen", "close_screen", "has_screen_open", "tell"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    edit(
        &mut c,
        &b,
        "                p.\n",
        "                world.\n",
    );
    let got = labels(&c.completion(&b, after(&c, &b, "                world.")));
    for want in ["trace", "open_screen"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    edit(
        &mut c,
        &b,
        "                world.\n",
        "                entity.\n",
    );
    let items = c.completion(&b, after(&c, &b, "                entity."));
    let got = labels(&items);
    for want in ["damage", "heal", "apply_effect"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    let damage = items.iter().find(|i| i["label"] == "damage").unwrap();
    assert_eq!(
        damage["detail"],
        "fn Entity.damage(amount: float, kind: DamageType, by: Entity? = none, region: HitRegion? = none)",
        "{damage:#}"
    );

    // Client code (checked with the mod above): words, the camera and its shake,
    // particles, a request.
    let h = c.open(&m.join("scripts/book_hud.pta"));
    c.drain();
    let hv = md(&c.hover(&h, c.pos(&h, "draw.text", 0, 6)));
    assert!(
        hv.contains("fn Draw.text(words: text, at: Vec3, colour: Colour = .white, size: TextSize = .body, on_top: bool = false)"),
        "{hv}"
    );
    for (typed, wants) in [
        ("draw.", &["text", "line", "ring"][..]),
        (
            "camera.",
            &["position", "forward", "up", "fov", "shake"][..],
        ),
        ("entity.", &["play_particles", "play_cue", "socket"][..]),
        ("requests.", &["send"][..]),
    ] {
        let text = c.text(&h).replacen(
            "        let hand =",
            &format!("        {typed}\n        let hand ="),
            1,
        );
        c.change(&h, &text);
        let got = labels(&c.completion(&h, after(&c, &h, &format!("        {typed}"))));
        for want in wants {
            assert!(
                got.contains(&want.to_string()),
                "`{typed}{want}` among {got:?}"
            );
        }
        let text = c.text(&h).replacen(&format!("        {typed}\n"), "", 1);
        c.change(&h, &text);
    }
    assert_eq!(c.stop(), 0);
}

/// creatures-1b's style [H6]: `brain.style` completes and hovers as the brain's
/// `BrainStyle?`, read and set by a style's key.
#[test]
fn a_brains_style_completes_and_hovers() {
    let Some(engine) = engine() else { return };
    let dir = folder("creatures-1b-names");
    let m = dir.join("patina-magpie");
    copy_test_mod("patina-magpie", &m);
    let mut c = Client::start(Some(&engine), magpie_options());
    let p = c.open(&m.join("scripts/magpie.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    edit(
        &mut c,
        &p,
        "    event hid(kind: Item)",
        "    on brain.activity_changed(from: Activity?, to: Activity?) {\n        if brain.style != none {\n            brain.style = none\n        }\n    }\n\n    event hid(kind: Item)",
    );
    let d = c.diagnostics(&p);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let h = md(&c.hover(&p, c.pos(&p, "brain.style !=", 0, 8)));
    assert!(h.contains("Brain.style: BrainStyle?"), "{h}");
    edit(
        &mut c,
        &p,
        "        nest.put_or_drop(stack)",
        "        brain.\n        nest.put_or_drop(stack)",
    );
    let items = c.completion(&p, after(&c, &p, "        brain."));
    let style: Vec<&Value> = items.iter().filter(|i| i["label"] == "style").collect();
    assert!(!style.is_empty(), "{:?}", labels(&items));
    assert!(
        style.iter().any(|i| i["detail"]
            .as_str()
            .unwrap_or("")
            .contains("Brain.style: BrainStyle?")),
        "{style:#?}"
    );
    assert_eq!(c.stop(), 0);
}

/// Batch J's names [A5, A6, B3, B7; lang-core-4, blocks-1b]: a map written out with
/// entries, a `unique struct` kept in a map's entry and spent with `destroy()` (which
/// completes and hovers on the struct's value), `Loot.roll` as a loop's list, and a
/// block's needed component's function.
#[test]
fn unique_structs_map_literals_and_loot_rolls_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("batch-j-names");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    write(
        &m,
        "scripts/tickets.pta",
        "// Test-only (batch J's language-server check).
unique struct Ticket {
    seat: int
}

component Booth {
    var held: [int: Ticket] = [:]

    on use(by: Player) {
        let names = [1: \"a\", 2: \"b\"]
        held[names.count] = Ticket(seat: 3)
        if let back = held.remove(1) {
            back.destroy()
        }
    }
}
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let t = c.open(&m.join("scripts/tickets.pta"));
    c.drain();
    let d = c.diagnostics(&t);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // `destroy()`: hover, and among a unique struct's members.
    let h = md(&c.hover(&t, c.pos(&t, "back.destroy", 0, 6)));
    assert!(h.contains("fn Ticket.destroy()"), "{h}");
    edit(
        &mut c,
        &t,
        "            back.destroy()",
        "            back.\n            back.destroy()",
    );
    let items = c.completion(&t, after(&c, &t, "            back."));
    let got = labels(&items);
    for want in ["seat", "destroy"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }

    // A roll in a block's loop, and a block's needed component.
    let p = c.open(&m.join("scripts/pinata.pta"));
    c.drain();
    let h = md(&c.hover(&p, c.pos(&p, "Loot.roll", 0, 6)));
    assert!(
        h.contains("fn Loot.roll(table: LootTable) -> [ItemStack]"),
        "{h}"
    );
    let k = c.open(&m.join("scripts/keeper.pta"));
    c.drain();
    let h = md(&c.hover(&k, c.pos(&k, "counter.add", 0, 9)));
    assert!(h.contains("Counter.add() -> int"), "{h}");
    assert_eq!(c.stop(), 0);
}

/// versioning-1 [Q7, O5]: an enum case's `was` and a struct's `was` check clean, and a
/// trait value's `names` completes.
#[test]
fn renamed_cases_and_structs_check_and_names_completes() {
    let Some(engine) = engine() else { return };
    let dir = folder("versioning-names");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    write(
        &m,
        "scripts/shapes.pta",
        "// Test-only (versioning-1's language-server check).
enum Weather { clear, rain was drizzle, storm was [gale, squall] }

trait Shape {
    fn area() -> int => 0
}

struct Plate: Shape was Square {
    side: int = 1
    fn area() -> int => side * side
}

component Shelf {
    var weather = Weather.clear
    var squares = 0

    fn count(s: Shape) {
        if s.names.contains(\"Square\") { squares += 1 }
    }

    on use(by: Player) {
        count(Plate(side: 2))
    }
}
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let t = c.open(&m.join("scripts/shapes.pta"));
    c.drain();
    let d = c.diagnostics(&t);
    assert!(errors(&d).is_empty(), "{d:#?}");
    edit(
        &mut c,
        &t,
        "        if s.names",
        "        s.\n        if s.names",
    );
    let items = c.completion(&t, after(&c, &t, "        s."));
    let got = labels(&items);
    for want in ["area", "names"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    assert_eq!(c.stop(), 0);
}

/// Batch K: an `Area` and `wait world.fill` (the crops' test-only mason), and a mod's
/// own function with parameter defaults (base-lib-3), which hover and show in signature
/// help with their defaults, as a host member's do.
#[test]
fn areas_fills_and_parameter_defaults_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("batch-k-names");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    write(
        &m,
        "scripts/medic.pta",
        "// Test-only (batch K's language-server check).
component Medic {
    var healed = 0

    fn heal(amount: int, bonus: int = 5, lasting: time = 2s, note: string = \"\") {
        healed += amount + bonus
    }

    on use(by: Player) {
        heal(5)
        heal(1, bonus: 2)
    }
}
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // Defaults: in the hover, the signature help and the completion's detail.
    let t = c.open(&m.join("scripts/medic.pta"));
    c.drain();
    let d = c.diagnostics(&t);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let want =
        "fn Medic.heal(amount: int, bonus: int = 5, lasting: time = 2s, note: string = \"\")";
    let h = md(&c.hover(&t, c.pos(&t, "heal(5)", 0, 1)));
    assert!(h.contains(want), "{h}");
    let s = c.signature(&t, after(&c, &t, "heal(1, bonus: "));
    assert_eq!(s["signatures"][0]["label"], want, "{s:#}");
    assert_eq!(s["activeParameter"], 1, "{s:#}");
    assert_eq!(
        s["signatures"][0]["parameters"][1]["label"],
        "bonus: int = 5"
    );
    edit(&mut c, &t, "        heal(5)", "        \n        heal(5)");
    let items = c.completion(&t, after(&c, &t, "on use(by: Player) {\n        "));
    let heal = items
        .iter()
        .find(|i| i["label"] == "heal")
        .expect("heal offered");
    assert!(
        heal["detail"]
            .as_str()
            .unwrap_or("")
            .contains("lasting: time = 2s"),
        "{heal:#}"
    );

    // An area's cases, and the fill's failure cases in its match.
    let mason = c.open(&m.join("scripts/mason.pta"));
    c.drain();
    assert!(errors(&c.diagnostics(&mason)).is_empty());
    edit(
        &mut c,
        &mason,
        "        let far",
        "        let a = Area.\n        let far",
    );
    let items = c.completion(&mason, after(&c, &mason, "let a = Area."));
    let bx = items
        .iter()
        .find(|i| i["label"] == "box")
        .expect("box offered");
    assert_eq!(
        bx["detail"], "Area.box(from: BlockPos, to: BlockPos)",
        "{bx:#}"
    );
    edit(&mut c, &mason, "        let a = Area.\n", "");
    let items = c.completion(&mason, after(&c, &mason, "            ."));
    let got = labels(&items);
    for want in ["refused", "conflict"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    assert_eq!(c.stop(), 0);
}

/// client-team's names [P1, P6, M6]: a body's input (`entity.input.held`, `.value`,
/// `me.input` in client code), client code's `on press`, and a team kind's changes
/// (`team.join`, `leave`, `disband`, `player.teams`) check clean, complete and hover.
#[test]
fn input_reads_client_presses_and_team_changes_complete_and_hover() {
    let Some(engine) = engine() else { return };
    let dir = folder("client-team-names");
    let m = dir.join("patina-input");
    copy_test_mod("patina-input", &m);
    write(
        &m,
        "data/team_kinds/party.ron",
        "(id: \"patina-input:party\", per_player: One)\n",
    );
    write(
        &m,
        "scripts/party.pta",
        "// Test-only (client-team's language-server check).
component Party {
    var held = 0
    var steer = 0.0
    var listed = 0

    on request shuffle(player: Player) {
        if entity.input.held(@patina-input:charge) { held += 1 }
        steer = player.input.value(@patina-input:charge).x / 1m
        listed = player.teams(Party).count
        if let t = player.team(Party) {
            t.leave(player)
            t.join(player) ?? return
        }
    }
}
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let t = c.open(&m.join("scripts/party.pta"));
    c.drain();
    let d = c.diagnostics(&t);
    // A button's value is the one mistake here (P0515), at its key.
    let codes: Vec<String> = errors(&d)
        .iter()
        .map(|e| e["code"].as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(codes, ["P0515"], "{d:#?}");
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    let h = md(&c.hover(&t, c.pos(&t, "input.held", 0, 7)));
    assert!(h.contains("fn Input.held(action: Action) -> bool"), "{h}");
    let h = md(&c.hover(&t, c.pos(&t, "teams(Party)", 0, 2)));
    assert!(
        h.contains("fn Player.teams(kind: TeamKind) -> [Team]"),
        "{h}"
    );
    let h = md(&c.hover(&t, c.pos(&t, "t.join", 0, 3)));
    assert!(
        h.contains("fn Team.join(player: Player)") && h.contains("TeamError"),
        "{h}"
    );

    edit(
        &mut c,
        &t,
        "            t.leave(player)",
        "            t.\n            t.leave(player)",
    );
    let got = labels(&c.completion(&t, after(&c, &t, "            t.")));
    for want in ["join", "leave", "disband"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }
    edit(
        &mut c,
        &t,
        "        if entity.input.held",
        "        entity.input.\n        if entity.input.held",
    );
    let got = labels(&c.completion(&t, after(&c, &t, "        entity.input.")));
    for want in ["held", "value"] {
        assert!(got.contains(&want.to_string()), "`{want}` among {got:?}");
    }

    // Client code's own press and input: `me.input` hovers as the player's.
    let s = c.open(&m.join("scripts/sight.pta"));
    c.drain();
    let h = md(&c.hover(&s, c.pos(&s, "me.input", 0, 4)));
    assert!(h.contains("Player.input"), "{h}");
    assert_eq!(c.stop(), 0);
}

/// A type alias hovers as it is declared, at its declaration and where it is used
/// [F12].
#[test]
fn a_type_alias_hovers_as_declared() {
    let Some(engine) = engine() else { return };
    let dir = folder("aliases");
    let m = example_mod(&dir, "01-door");
    write(
        &m,
        "scripts/critters.pta",
        "pub type Critter = Entity with Stats\n\npub component Stats {\n    pub var health = 100\n}\n\ncomponent Trainer {\n    on use(user: Player) {\n        if let foe: Critter = user.entity_within(8m) {\n            user.tell(\"{foe.Stats.health}\")\n        }\n    }\n}\n",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let critters = c.open(&m.join("scripts/critters.pta"));
    c.drain();
    let d = c.diagnostics(&critters);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    for (needle, at) in [("Critter =", 1), ("Critter = user", 1)] {
        let pos = c.pos(&critters, needle, 0, at);
        let h = md(&c.hover(&critters, pos));
        assert!(
            h.contains("pub type Critter = Entity with Stats"),
            "{needle}: {h}"
        );
    }
    assert_eq!(c.stop(), 0);
}
