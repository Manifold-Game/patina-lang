//! `patina lsp` over stdio, with the examples' real files (spec `specs/tools-lsp.md`,
//! milestone 1): diagnostics as you type and their fixes as code actions, hover, go
//! to definition within a mod, formatting, and the protocol's own rules.

mod lsp_support;
use lsp_support::*;

use serde_json::{Value, json};

/// The door's designed mistakes (`examples/scripts/01-door/mistakes`), typed into
/// the open file: each gives its designed error at its line and token, and the
/// error's fix, applied as the editor applies a code action, takes it away.
#[test]
fn a_mistake_typed_is_its_designed_error_and_its_fix_applies() {
    let Some(engine) = engine() else { return };
    let dir = folder("mistakes");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    for u in [&hinge, &door] {
        let d = c.diagnostics(u);
        assert!(errors(&d).is_empty(), "the door builds: {d:#?}");
    }
    let mistakes = root().join("examples/scripts/01-door/mistakes");
    let mut names: Vec<String> = std::fs::read_dir(&mistakes)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".pta"))
        .collect();
    names.sort();
    assert_eq!(names, ["h1.pta", "h2.pta", "k1.pta", "k2.pta", "k3.pta"]);
    for name in names {
        let text = std::fs::read_to_string(mistakes.join(&name)).unwrap();
        let want: Value = serde_json::from_str(
            &std::fs::read_to_string(mistakes.join(name.replace(".pta", ".expect.json"))).unwrap(),
        )
        .unwrap();
        // The file the mistake is a version of: the one declaring its component.
        let u = if text.contains("component Hinge") {
            &hinge
        } else {
            &door
        };
        let original = c.text(u).to_string();
        c.change(u, &text);
        let diags = c.diagnostics(u);
        let first = errors(&diags)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("{name}: no error: {diags:#?}"));
        let line = want["line"].as_u64().unwrap() - 1;
        assert_eq!(first["range"]["start"]["line"], line, "{name}: {first:#}");
        assert_eq!(covered(c.text(u), &first["range"]), want["token"], "{name}");
        let said = format!(
            "{}\nhelp: {}",
            want["message"].as_str().unwrap(),
            want["help"].as_str().unwrap()
        );
        assert_eq!(first["message"], said, "{name}");
        assert_eq!(first["source"], "patina");
        assert!(
            first["code"].as_str().unwrap().starts_with('P'),
            "{first:#}"
        );
        // The fix, offered at the error's range.
        let actions = c.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": u },
                "range": first["range"],
                "context": { "diagnostics": [first] },
            }),
        )["result"]
            .clone();
        let action = actions
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["title"] == want["fix"])
            .unwrap_or_else(|| panic!("{name}: no `{}` among {actions:#}", want["fix"]))
            .clone();
        assert_eq!(action["kind"], "quickfix");
        let edits = action["edit"]["changes"][u.as_str()]
            .as_array()
            .unwrap()
            .clone();
        c.apply(u, &edits);
        let after = c.diagnostics(u);
        assert!(
            !errors(&after)
                .iter()
                .any(|d| d["range"]["start"]["line"] == line
                    && d["message"]
                        .as_str()
                        .unwrap()
                        .starts_with(want["message"].as_str().unwrap())),
            "{name}: the fix leaves the error: {after:#?}"
        );
        // Back to the example for the next one.
        c.change(u, &original);
        assert!(errors(&c.diagnostics(u)).is_empty());
    }
    assert_eq!(c.stop(), 0);
}

#[test]
fn hover_says_types_signatures_docs_and_ranges() {
    let Some(engine) = engine() else { return };
    let dir = folder("hover");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // A setting where it is read: its declaration.
    let at = c.pos(&hinge, "open_angle }", 0, 2);
    let h = c.hover(&hinge, at);
    assert!(md(&h).contains("let open_angle: angle = 90deg"), "{h:#}");
    // A setting's end-of-line comment is its tooltip [E6].
    let at = c.pos(&hinge, "pivot", 0, 1);
    let h = c.hover(&hinge, at);
    assert!(md(&h).contains("a dropdown of the model's parts"), "{h:#}");
    // A var, read in a body.
    let at = c.pos(&hinge, "set_open(!open)", 0, 10);
    let h = c.hover(&hinge, at);
    assert!(md(&h).contains("var open: bool"), "{h:#}");
    // A call of another component's function: its signature.
    let at = c.pos(&door, "toggle()", 0, 2);
    let h = c.hover(&door, at);
    assert!(md(&h).contains("pub fn Hinge.toggle()"), "{h:#}");
    // The event a handler hears: the host's, with the prelude's doc.
    let at = c.pos(&door, "on use(player", 0, 4);
    let h = c.hover(&door, at);
    assert!(md(&h).starts_with("```patina\nevent use("), "{h:#}");
    // A function's own name, where it is declared.
    let at = c.pos(&hinge, "fn set_open", 0, 4);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("pub fn Hinge.set_open(opening: bool)"),
        "{h:#}"
    );
    // A parameter.
    let at = c.pos(&hinge, "opening: bool", 0, 1);
    let h = c.hover(&hinge, at);
    assert!(md(&h).contains("param opening: bool"), "{h:#}");
    // A host function, with the prelude's doc.
    let at = c.pos(&hinge, "play_sound", 0, 2);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("fn ") && md(&h).contains("play_sound("),
        "{h:#}"
    );

    // A `///` doc above a function, typed in [C-L2]; and a range says whether its
    // end is included [T4].
    let text = c.text(&hinge).replace(
        "    pub fn toggle() {\n        set_open(!open)\n",
        "    /// Opens a shut door and shuts an open one.\n    pub fn toggle() {\n        set_open(!open)\n        for i in 1..3 {\n            print(\"{i}\")\n        }\n",
    );
    c.change(&hinge, &text);
    assert!(errors(&c.diagnostics(&hinge)).is_empty());
    let at = c.pos(&door, "toggle()", 0, 2);
    let h = c.hover(&door, at);
    assert!(
        md(&h).contains("Opens a shut door and shuts an open one."),
        "{h:#}"
    );
    let at = c.pos(&hinge, "1..3", 0, 1);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("`1..3` counts from `1` to `3`, **including** `3`"),
        "{h:#}"
    );
    // Nothing to say on a blank line.
    let at = json!({ "line": 2, "character": 0 });
    assert_eq!(c.hover(&hinge, at), Value::Null);
    assert_eq!(c.stop(), 0);
}

#[test]
fn definition_goes_to_the_declaration_in_the_mod() {
    let Some(engine) = engine() else { return };
    let dir = folder("definition");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    let door = c.open(&m.join("scripts/locked_door.pta"));
    c.drain();
    let def = |c: &mut Client, uri: &str, pos: Value| -> Value {
        c.request(
            "textDocument/definition",
            json!({ "textDocument": { "uri": uri }, "position": pos }),
        )["result"]
            .clone()
    };
    // Another file's function.
    let at = c.pos(&door, "toggle()", 0, 3);
    let got = def(&mut c, &door, at);
    assert_eq!(got["uri"], hinge.as_str(), "{got:#}");
    assert_eq!(covered(c.text(&hinge), &got["range"]), "toggle");
    // A member in its own file.
    let at = c.pos(&hinge, "set_open(!open)", 0, 11);
    let got = def(&mut c, &hinge, at);
    assert_eq!(got["uri"], hinge.as_str());
    let want = c.pos(&hinge, "var open", 0, 4);
    assert_eq!(got["range"]["start"], want, "{got:#}");
    // A parameter where it is used.
    let at = c.pos(&hinge, "open = opening", 0, 8);
    let got = def(&mut c, &hinge, at);
    assert_eq!(got["range"]["start"], c.pos(&hinge, "opening: bool", 0, 0));
    // A component's name in a `needs`.
    let at = c.pos(&door, ": Hinge", 0, 3);
    let got = def(&mut c, &door, at);
    assert_eq!(got["uri"], hinge.as_str(), "{got:#}");
    assert_eq!(got["range"]["start"], c.pos(&hinge, "Hinge {", 0, 0));
    // An event it emits.
    let at = c.pos(&hinge, "emit opened", 0, 6);
    let got = def(&mut c, &hinge, at);
    assert_eq!(
        got["range"]["start"],
        c.pos(&hinge, "event opened", 0, 6),
        "{got:#}"
    );
    // A host function: its declaration in the host's prelude, a file the server
    // keeps for the editor (milestone 2; `lsp_editing` covers it).
    let at = c.pos(&hinge, "play_sound", 0, 2);
    let got = def(&mut c, &hinge, at);
    assert!(
        got["uri"]
            .as_str()
            .is_some_and(|u| u.ends_with("/manifold.pta")),
        "{got:#}"
    );
    assert_eq!(c.stop(), 0);
}

#[test]
fn formatting_goes_through_the_formatter() {
    let Some(engine) = engine() else { return };
    let dir = folder("format");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    c.drain();
    let original = c.text(&hinge).to_string();
    let format = |c: &mut Client, uri: &str| -> Value {
        c.request(
            "textDocument/formatting",
            json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
        )["result"]
            .clone()
    };
    // The example is formatted already: no edits.
    assert_eq!(format(&mut c, &hinge), json!([]));
    let messy = original
        .replace("    var open = false", "  var open=false")
        .replace("        set_open(!open)", "            set_open( !open )");
    c.change(&hinge, &messy);
    let edits = format(&mut c, &hinge);
    let edits = edits.as_array().unwrap().clone();
    assert_eq!(edits.len(), 1, "one edit over what changed: {edits:#?}");
    c.apply(&hinge, &edits);
    assert_eq!(c.text(&hinge), original);
    // A file that doesn't parse is left as it is (its error is a diagnostic).
    c.change(&hinge, &original.replace("var open = false", "var = false"));
    assert_eq!(format(&mut c, &hinge), Value::Null);
    assert_eq!(c.stop(), 0);
}

/// The largest example: every script checks clean on open, an edit inside one
/// handler is checked as you type, and a save gives `patina check`'s answer.
#[test]
fn the_questbook_checks_as_you_type() {
    let Some(engine) = engine() else { return };
    let dir = folder("questbook");
    let m = questbook(&dir);
    let mut c = Client::start(Some(&engine), questbook_options());
    let mut uris = Vec::new();
    for name in [
        "questbook.pta",
        "quests.pta",
        "tasks.pta",
        "progress.pta",
        "rewards.pta",
    ] {
        uris.push(c.open(&m.join("scripts").join(name)));
    }
    for u in &uris {
        let d = c.diagnostics(u);
        assert!(errors(&d).is_empty(), "{u}: {d:#?}");
    }
    c.drain();
    // A case in a `match` arm's pattern: the matched value's enum's, and where it is
    // declared (another file).
    let kinds = uris[2].clone();
    let at = c.pos(&kinds, ".picked_up", 0, 3);
    let h = c.hover(&kinds, at.clone());
    let said = h["contents"]["value"].as_str().unwrap_or("").to_string();
    assert!(
        said.contains("Happened.picked_up(kind: Item, amount: int)"),
        "{h:#}"
    );
    let got = c.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": kinds }, "position": at }),
    )["result"]
        .clone();
    // `Happened` is base-quests' (ladder-on-base 2): its case is in that pack's folder.
    let (path, said) = at_location(&got);
    assert_eq!(said, "picked_up", "{got:#}");
    assert!(
        path.ends_with("base-quests/scripts/happenings.pta"),
        "{}",
        path.display()
    );
    let tasks = uris[3].clone();
    // An unknown name typed into a function.
    let text = c.text(&tasks).to_string();
    let broken = text.replacen("return opened", "return nope", 1);
    assert_ne!(broken, text);
    c.change(&tasks, &broken);
    let d = c.diagnostics(&tasks);
    assert!(
        errors(&d)
            .iter()
            .any(|e| covered(c.text(&tasks), &e["range"]) == "nope"),
        "{d:#?}"
    );
    // Undone: clean again.
    c.change(&tasks, &text);
    assert!(errors(&c.diagnostics(&tasks)).is_empty());
    // Saved: the full check, as `patina check`.
    c.notify(
        "textDocument/didSave",
        json!({ "textDocument": { "uri": tasks } }),
    );
    assert!(errors(&c.diagnostics(&tasks)).is_empty());
    // A data file's error goes to the data file [Q2].
    let harvest = m.join("data/quests/harvest.ron");
    let chapter = std::fs::read_to_string(&harvest).unwrap();
    let h = c.open_text(&harvest, &chapter.replacen("count: 16", "count: \"x\"", 1));
    let _ = h;
    c.notify(
        "textDocument/didSave",
        json!({ "textDocument": { "uri": uri(&harvest) } }),
    );
    let d = c.diagnostics(&uri(&harvest));
    assert!(!errors(&d).is_empty(), "{d:#?}");
    assert_eq!(c.stop(), 0);
}

/// What saving an edit does to the running game is said on the edit, without a save
/// (O5, "the studio warns on the edit"): the full check follows the front end's.
#[test]
fn a_reload_warning_follows_the_edit() {
    let Some(engine) = engine() else { return };
    let dir = folder("reload");
    let m = questbook(&dir);
    // What a `patina watch` beside the editor wrote: the game runs it.
    let packs = questbook_packs();
    let with: Vec<&std::path::Path> = packs.iter().map(std::path::PathBuf::as_path).collect();
    build(&engine, &m, &with);
    let mut c = Client::start(Some(&engine), questbook_options());
    let progress = c.open(&m.join("scripts/progress.pta"));
    assert!(errors(&c.diagnostics(&progress)).is_empty());
    let text = c.text(&progress).to_string();
    c.change(
        &progress,
        &text.replacen("    var seen = -1", "    sync(owner) var seen = -1", 1),
    );
    let d = c.diagnostics_until(&progress, |d| d.iter().any(|x| x["code"] == "P0971"));
    let w = d.iter().find(|x| x["code"] == "P0971").unwrap();
    assert_eq!(w["severity"], 2, "a warning: {w:#}");
    assert!(
        covered(c.text(&progress), &w["range"]).contains("seen"),
        "{w:#}"
    );
    // Undone: the front end's answer, then the full check's, warn of nothing.
    c.change(&progress, &text);
    for _ in 0..2 {
        let d = c.diagnostics(&progress);
        assert!(!d.iter().any(|x| x["code"] == "P0971"), "{d:#?}");
    }
    assert_eq!(c.stop(), 0);
}

#[test]
fn a_file_in_no_mod_gets_its_syntax_errors_and_nothing_else() {
    let dir = folder("loose");
    write(&dir, "loose.pta", "component A {\n    var = 1\n}\n");
    let mut c = Client::start(None, json!({}));
    let u = c.open(&dir.join("loose.pta"));
    let d = c.diagnostics(&u);
    assert_eq!(d.len(), 1, "{d:#?}");
    assert_eq!(d[0]["code"], "P0101");
    c.change(&u, "component A {\n    var a = 1\n}\n");
    assert_eq!(c.diagnostics(&u), Vec::<Value>::new());
    // Formatting needs no mod and no engine.
    c.change(&u, "component A {\n  var a = 1\n}\n");
    let r = c.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": u }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    assert_eq!(r["result"][0]["newText"], "  ", "{r:#}");
    assert_eq!(c.stop(), 0);
}

#[test]
fn a_mod_with_no_host_bundle_says_so_once_and_gives_syntax_errors() {
    let dir = folder_outside("nohost");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(None, json!({}));
    let u = c.open_text(
        &m.join("scripts/hinge.pta"),
        "component Hinge {\n    var = 1\n}\n",
    );
    let d = c.diagnostics(&u);
    assert_eq!(d.len(), 1, "{d:#?}");
    assert_eq!(d[0]["code"], "P0101");
    assert_eq!(c.stop(), 0);
}

#[test]
fn the_protocol_rules_hold() {
    let mut c = Client::start(None, json!({}));
    // An unknown method.
    let r = c.request("textDocument/semanticTokens/full", json!({}));
    assert_eq!(r["error"]["code"], -32601, "{r:#}");
    // A request cancelled before it is worked is answered as cancelled.
    c.send(&json!({ "jsonrpc": "2.0", "method": "$/cancelRequest", "params": { "id": 99 } }));
    c.send(&json!({ "jsonrpc": "2.0", "id": 99, "method": "textDocument/hover", "params": {} }));
    let r = c.response(99);
    // Either it came in one batch with its cancel, or alone after it: never worked.
    assert!(
        r["error"]["code"] == -32800 || r["error"]["code"] == -32602,
        "{r:#}"
    );
    // A frame that isn't JSON: a parse error, and the server goes on.
    let stdin_bytes = b"Content-Length: 3\r\n\r\n{x}";
    c.send_raw(stdin_bytes);
    let r = c.request("shutdown", Value::Null);
    assert_eq!(r["result"], Value::Null);
    // After shutdown, requests are refused; exit then ends it with 0.
    let r = c.request("textDocument/hover", json!({}));
    assert_eq!(r["error"]["code"], -32600, "{r:#}");
    c.notify("exit", Value::Null);
    assert_eq!(c.wait(), 0);
}

#[test]
fn exit_without_shutdown_is_exit_code_1_and_requests_wait_for_initialize() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_patina"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for msg in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "textDocument/hover", "params": {} }),
        json!({ "jsonrpc": "2.0", "method": "exit" }),
    ] {
        let body = serde_json::to_vec(&msg).unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        stdin.write_all(&body).unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("-32002"), "{said}");
}

/// lang-core-1's syntax in the editor: a case nested in an arm's pattern is its case
/// value's type's (labelled or by position), a parameter of any number of values
/// shows as declared, each range form says which way it counts and whether its end
/// is in, and formatting spaces the new forms.
#[test]
fn the_core_1_syntax_hovers_goes_to_its_cases_and_formats() {
    let Some(engine) = engine() else { return };
    let dir = folder("core1");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    let added = "enum Speed { slow, fast }
enum Move {
    go(speed: Speed, steps: int)
    stop
}

";
    let members = "    fn total(values: ..int) -> int {
        var sum = 0
        for v in values { sum += v }
        return sum
    }

    fn walk(m: Move) -> int => match m {
        .go(.fast, 3) => 1
        .go(speed: .slow, steps: s) where s > 5 => 2
        else => 0
    }

    fn counts() {
        for i in 0 until 4 { print(\"{i}\") }
        for i in 10 down_to 1 step 3 { print(\"{i}\") }
        for i in 0..100 step 10 { print(\"{i}\") }
    }

    pub fn toggle() {";
    let text = format!("{added}{}", c.text(&hinge)).replacen("    pub fn toggle() {", members, 1);
    c.change(&hinge, &text);
    let d = c.diagnostics(&hinge);
    assert!(errors(&d).is_empty(), "{d:#?}");

    // A parameter of any number of values, as declared [C12].
    let at = c.pos(&hinge, "fn total", 0, 4);
    assert!(
        md(&c.hover(&hinge, at)).contains("fn Hinge.total(values: ..int) -> int"),
        "the declaration"
    );
    // A case at the top is the matched value's type's; one nested in its values is
    // that value's type's, by position or by label.
    let at = c.pos(&hinge, ".go(.fast", 0, 2);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("Move.go(speed: Speed, steps: int)"),
        "{h:#}"
    );
    let at = c.pos(&hinge, ".fast, 3", 0, 2);
    let h = c.hover(&hinge, at.clone());
    assert!(md(&h).contains("Speed.fast"), "{h:#}");
    let got = c.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": hinge }, "position": at }),
    )["result"]
        .clone();
    assert_eq!(
        got["range"]["start"],
        c.pos(&hinge, "fast }", 0, 0),
        "{got:#}"
    );
    let at = c.pos(&hinge, ".slow, steps", 0, 2);
    let h = c.hover(&hinge, at);
    assert!(md(&h).contains("Speed.slow"), "{h:#}");
    // A name the arm gives a value is its local.
    let at = c.pos(&hinge, "steps: s)", 0, 7);
    let h = c.hover(&hinge, at);
    assert!(md(&h).contains("s: int"), "{h:#}");
    // A value's label names no case.
    let at = c.pos(&hinge, "speed: .slow", 0, 2);
    assert!(!md(&c.hover(&hinge, at)).contains("Speed."));

    // Each range form [T4].
    let at = c.pos(&hinge, "until 4", 0, 2);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("`0 until 4` counts from `0` up to `4`, **not including** `4`"),
        "{h:#}"
    );
    let at = c.pos(&hinge, "step 3", 0, 1);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("`10 down_to 1 step 3` counts down from `10` to `1` in steps of `3`, **including** `1` when a step lands on it"),
        "{h:#}"
    );
    // The range's own operator says it whole, with its step.
    let at = c.pos(&hinge, "down_to 1", 0, 2);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("`10 down_to 1 step 3` counts down"),
        "{h:#}"
    );
    let at = c.pos(&hinge, "0..100", 0, 1);
    let h = c.hover(&hinge, at);
    assert!(
        md(&h).contains("`0..100 step 10` counts from `0` to `100` in steps of `10`, **including** `100` when a step lands on it"),
        "{h:#}"
    );
    // Inside one end, the end's own hover.
    let at = c.pos(&hinge, "0..100", 0, 4);
    assert!(!md(&c.hover(&hinge, at)).contains("counts"));

    // Formatting spaces the new forms.
    let messy = text
        .replace("values: ..int", "values:..int")
        .replace("0 until 4", "0  until 4")
        .replace(".go(.fast, 3)", ".go( .fast ,3 )");
    c.change(&hinge, &messy);
    let edits = c.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": hinge }, "options": { "tabSize": 4, "insertSpaces": true } }),
    )["result"]
        .clone();
    let edits = edits.as_array().unwrap().clone();
    c.apply(&hinge, &edits);
    assert_eq!(c.text(&hinge), text);
    assert_eq!(c.stop(), 0);
}

/// The strings of the standard library (C02) in the editor: each operation hovers
/// with what it takes and gives and its words, read as a value or called, and a
/// file using them formats to itself.
#[test]
fn a_strings_operations_hover_with_their_signatures_and_words() {
    let Some(engine) = engine() else { return };
    let dir = folder("strings");
    let m = example_mod(&dir, "01-door");
    let mut c = Client::start(Some(&engine), json!({}));
    let hinge = c.open(&m.join("scripts/hinge.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    let members = "    fn keys() -> int {
        let key: string = \"game:harvest/first/seeds\"
        var n = key.length
        if key.trimmed.lowercased == key.uppercased { n += 1 }
        if key.starts_with(\"game:\") && key.ends_with(\"/seeds\") { n += 1 }
        if let rest = key.after(\"game:\") { n += rest.length }
        if let rest = key.before(\"/seeds\") { n += rest.length }
        if key.contains(\"harvest\") { n += key.first(4).length + key.last(5).length }
        for p in key.split(by: \"/\") { n += p.length }
        return n
    }

    pub fn toggle() {";
    let text = c.text(&hinge).replacen("    pub fn toggle() {", members, 1);
    c.change(&hinge, &text);
    let d = c.diagnostics(&hinge);
    assert!(errors(&d).is_empty(), "{d:#?}");
    for (needle, into, sig, words) in [
        (
            "length\n",
            1,
            "let string.length: int",
            "How many characters",
        ),
        ("trimmed", 1, "let string.trimmed: string", "white space"),
        (
            "lowercased",
            1,
            "let string.lowercased: string",
            "Only ASCII letters",
        ),
        (
            "uppercased",
            1,
            "let string.uppercased: string",
            "`a` to `z` as `A` to `Z`",
        ),
        (
            "starts_with",
            1,
            "fn string.starts_with(x: string) -> bool",
            "starts with `x`",
        ),
        (
            "ends_with",
            1,
            "fn string.ends_with(x: string) -> bool",
            "ends with `x`",
        ),
        (
            "after(",
            1,
            "fn string.after(x: string) -> string?",
            "the rest after `x`",
        ),
        (
            "before(",
            1,
            "fn string.before(x: string) -> string?",
            "the mirror of",
        ),
        (
            "contains(",
            1,
            "fn string.contains(x: string) -> bool",
            "anywhere in the string",
        ),
        (
            "first(4)",
            1,
            "fn string.first(n: int) -> string",
            "The first `n` characters",
        ),
        (
            "last(5)",
            1,
            "fn string.last(n: int) -> string",
            "The last `n` characters",
        ),
        (
            "split(by",
            1,
            "fn string.split(by: string) -> [string]",
            "empty ones kept",
        ),
    ] {
        let at = c.pos(&hinge, needle, 0, into);
        let h = c.hover(&hinge, at);
        let got = md(&h);
        assert!(
            got.starts_with(&format!("```patina\n{sig}\n```")),
            "{needle}: {h:#}"
        );
        assert!(
            got.to_lowercase().contains(&words.to_lowercase()),
            "{needle}: {h:#}"
        );
    }
    // The receiver is still itself: a local read, its type.
    let at = c.pos(&hinge, "key.split", 0, 1);
    let h = c.hover(&hinge, at);
    assert_eq!(md(&h), "```patina\nstring\n```", "{h:#}");
    // Formatting a file that uses them changes nothing.
    let edits = c.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": hinge }, "options": { "tabSize": 4, "insertSpaces": true } }),
    )["result"]
        .clone();
    assert!(
        edits.is_null() || edits.as_array().is_some_and(|e| e.is_empty()),
        "{edits:#}"
    );
    assert_eq!(c.stop(), 0);
}

/// blocks E6: a block's property hovers with what its definition gives each value
/// (the crops' test-only glowcap, `assets/blocks/glowcap.ron`): the state that gives
/// stage 0 its own model, the one that lights stage 2 and gives it a loot table, and
/// the part of its model drawn only on some stages.
#[test]
fn a_block_property_hovers_with_its_states() {
    let Some(engine) = engine() else { return };
    let dir = folder("block-states-hover");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let glowcap = c.open(&m.join("scripts/glowcap.pta"));
    assert!(errors(&c.diagnostics(&glowcap)).is_empty());
    let at = c.pos(&glowcap, "block.stage == 2", 0, 7);
    let h = c.hover(&glowcap, at);
    let said = h["contents"]["value"].as_str().unwrap_or("").to_string();
    for want in [
        "block.stage: int",
        "A property of `patina-crops:glowcap`, from 0 to 2 (glowcap.ron).",
        "- `stage 0`: its own model",
        "- `stage 2`: light 10 `#40C0FF`, loot `patina-crops:glowcap`",
        "1 part of its model is drawn only on some of its values.",
    ] {
        assert!(said.contains(want), "{want} in {h:#}");
    }
    assert_eq!(c.stop(), 0);
}

/// Inside a block definition (blocks E6, dec:2149/2158): a property hovers where it
/// is declared and where a state's `when` names it, as `block.stage` does in the
/// script; the key says the script typed from it; a state's loot table says the
/// catalog has it; a `settings` key is the script's setting. Completion offers a
/// `when`'s properties and their values, the script's settings not yet given and the
/// loot tables.
#[test]
fn a_block_definition_hovers_and_completes() {
    let Some(engine) = engine() else { return };
    let dir = folder("block-def-hover");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let def = c.open(&m.join("assets/blocks/glowcap.ron"));
    let night = c.open(&m.join("assets/blocks/nightbloom.ron"));
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();

    // The property, where it is declared and where a state names it.
    for at in [
        c.pos(&def, "(name: \"stage\"", 0, 9),
        c.pos(&def, "(props: {\"stage\": \"0\"}), shape", 0, 11),
        c.pos(&def, "(props: {\"stage\": \"2\"}), light", 0, 19),
    ] {
        let said = md(&c.hover(&def, at));
        for want in [
            "block.stage: int",
            "A property of `patina-crops:glowcap`, from 0 to 2 (glowcap.ron).",
            "- `stage 2`: light 10 `#40C0FF`, loot `patina-crops:glowcap`",
            "Its default is `0`.",
        ] {
            assert!(said.contains(want), "{want} in {said}");
        }
    }
    // The key, and a state's loot table.
    let at = c.pos(
        &def,
        "\"patina-crops:glowcap\",
",
        0,
        3,
    );
    let said = md(&c.hover(&def, at));
    assert!(said.contains("block @patina-crops:glowcap"), "{said}");
    assert!(
        said.contains("Typed from this definition: `block Glowcap` (glowcap.pta)."),
        "{said}"
    );
    let at = c.pos(&def, "loot: Some(\"patina-crops:glowcap", 0, 14);
    let said = md(&c.hover(&def, at));
    assert!(said.contains("A `loot_table` the catalog has"), "{said}");
    // A setting the definition gives a value: the script's, and its value here.
    let at = c.pos(&night, "\"grow_time\"", 0, 3);
    let said = md(&c.hover(&night, at.clone()));
    assert!(said.contains("let grow_time: time = 8min"), "{said}");
    assert!(said.contains("A setting of `block Nightbloom`"), "{said}");
    assert!(
        said.contains("This definition gives it its value"),
        "{said}"
    );
    let got = c.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": night }, "position": at }),
    )["result"]
        .clone();
    assert!(
        got["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("scripts/nightbloom.pta"),
        "{got:#}"
    );

    // Completion, between the quotes an editor closes: a `when`'s property, then its
    // values.
    let labels = |items: &[Value]| -> Vec<String> {
        items
            .iter()
            .map(|i| i["label"].as_str().unwrap_or("").to_string())
            .collect()
    };
    let text = c.text(&def).replacen(
        "    states: [
",
        "    states: [
        (when: (props: {\"\"})),
",
        1,
    );
    c.change(&def, &text);
    let at = c.pos(&def, "{\"\"}", 0, 2);
    assert_eq!(labels(&c.completion(&def, at)), ["stage"]);
    let text = c.text(&def).replacen("{\"\"}", "{\"stage\": \"\"}", 1);
    c.change(&def, &text);
    let at = c.pos(&def, "\"stage\": \"\"", 0, 10);
    assert_eq!(labels(&c.completion(&def, at)), ["0", "1", "2"]);
    // A state's loot table.
    let text = c.text(&def).replacen(
        "{\"stage\": \"\"}))",
        "{\"stage\": \"1\"}), loot: Some(\"\"))",
        1,
    );
    c.change(&def, &text);
    let at = c.pos(&def, "loot: Some(\"\")", 0, 12);
    let items = labels(&c.completion(&def, at));
    assert!(
        items.contains(&"patina-crops:glowcap".to_string()),
        "{items:?}"
    );
    // The script's settings the definition doesn't give yet.
    let text = c.text(&night).replacen(
        "settings: { \"grow_time\": 1.0 }",
        "settings: { \"grow_time\": 1.0, \"\" }",
        1,
    );
    c.change(&night, &text);
    let at = c.pos(&night, "1.0, \"\"", 0, 6);
    assert_eq!(labels(&c.completion(&night, at)), ["petal"]);
    assert_eq!(c.stop(), 0);
}

#[test]
fn the_code_in_text_hovers_goes_to_its_names_and_completes() {
    // FL C33: a `{…}` of text is in the syntax tree where it stands, so the server
    // reads the code in it as it reads any code.
    let Some(engine) = engine() else { return };
    let dir = folder("text-code");
    let m = example_mod(&dir, "04-tower-defense");
    let mut c = Client::start(Some(&engine), json!({}));
    let waves = c.open(&m.join("scripts/waves.pta"));
    c.drain();
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    // A local named in text: its type, and where it is declared.
    let at = c.pos(&waves, "{number}\"", 0, 2);
    let h = c.hover(&waves, at.clone());
    assert!(md(&h).contains("int"), "{h:#}");
    let got = c.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": waves }, "position": at }),
    )["result"]
        .clone();
    assert_eq!(
        got["range"]["start"],
        c.pos(&waves, "number in 1..wave_count", 0, 0),
        "{got:#}"
    );
    // Completion in the code of a `{…}`: a member after a dot, and a name.
    let text = c
        .text(&waves)
        .replacen("\"Wave {number}\"", "\"Wave {spawn_point.}\"", 1);
    c.change(&waves, &text);
    let at = c.pos(&waves, "{spawn_point.}", 0, 13);
    let items = c.completion(&waves, at);
    assert!(items.iter().any(|i| i["label"] == "position"), "{items:#?}");
    let text = c.text(&waves).replacen("{spawn_point.}", "{wave_c}", 1);
    c.change(&waves, &text);
    let at = c.pos(&waves, "{wave_c}", 0, 7);
    let items = c.completion(&waves, at);
    assert!(
        items.iter().any(|i| i["label"] == "wave_count"),
        "{items:#?}"
    );
    // The text around it completes nothing.
    let at = c.pos(&waves, "Wave {", 0, 3);
    assert!(c.completion(&waves, at).is_empty());
    assert_eq!(c.stop(), 0);
}

#[test]
fn a_data_file_being_typed_completes_fields_structs_and_keys() {
    // Q2, criterion 5: completion in a data file reads the text before the cursor
    // as typed (it rarely reads as RON), walked with the kind's structs.
    let Some(engine) = engine() else { return };
    let dir = folder("data-completion");
    let m = questbook(&dir);
    let mut c = Client::start(Some(&engine), questbook_options());
    let quests = c.open(&m.join("data/quests/harvest.ron"));
    c.drain();
    let labels = |items: &[Value]| -> Vec<String> {
        items
            .iter()
            .map(|i| i["label"].as_str().unwrap_or("").to_string())
            .collect()
    };
    let original = c.text(&quests).to_string();
    let seeds = r#"Collect(item: "base:wheat_seeds", count: 16)"#;
    // A field's name in a record: the struct's fields not written yet.
    let text = original.replacen(seeds, r#"Collect(item: "base:wheat_seeds", co"#, 1);
    c.change(&quests, &text);
    let at = c.pos(&quests, "wheat_seeds\", co", 0, 16);
    let got = labels(&c.completion(&quests, at));
    assert!(got.contains(&"count".to_string()), "{got:?}");
    assert!(!got.contains(&"item".to_string()), "{got:?}");
    // A value a trait types: the structs of the mod that offer it, and no others.
    let text = original.replacen(seeds, "Co", 1);
    c.change(&quests, &text);
    let at = c.pos(&quests, "kind: Co", 0, 8);
    let got = labels(&c.completion(&quests, at));
    assert!(
        got.contains(&"Collect".to_string()) && got.contains(&"Kill".to_string()),
        "{got:?}"
    );
    assert!(!got.contains(&"Items".to_string()), "{got:?}");
    // An asset's key inside its quotes: the catalog's keys of the field's kind.
    let text = original.replacen(seeds, r#"Collect(item: "ba"#, 1);
    c.change(&quests, &text);
    let at = c.pos(&quests, r#"item: "ba"#, 0, 9);
    let got = labels(&c.completion(&quests, at));
    assert!(got.contains(&"base:wheat_seeds".to_string()), "{got:?}");
    assert!(
        !got.contains(&"frostcraft:ice_golem".to_string()),
        "{got:?}"
    );
    // A tag's key: as the engine knows it, which is what data names it by (item 657).
    let text = original.replacen(seeds, r#"Report(key: "ga"#, 1);
    c.change(&quests, &text);
    let at = c.pos(&quests, r#"key: "ga"#, 0, 8);
    let got = labels(&c.completion(&quests, at));
    assert!(got.contains(&"game:visits".to_string()), "{got:?}");
    assert!(!got.iter().any(|g| g.contains(":tag/")), "{got:?}");
    assert_eq!(c.stop(), 0);
}

/// A `mod.toml` for a test mod `id`, depending on `deps` (`name = "^0.1"` lines).
fn a_manifest(id: &str, deps: &str) -> String {
    format!(
        "[package]\nid = \"{id}\"\nname = \"{id}\"\ndisplay_name = \"{id}\"\nversion = \"0.1.0\"\n\
         sdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"{}.component.wasm\"\n\
         data_format = 1\n\n[deps]\n{deps}\n[runtime]\nmemory = \"scratch\"\n",
        id.replace('-', "_")
    )
}

/// What a dependency marks `deprecated("…")`: its use is a warning, and hover says
/// why [X6; crossmod-1 I].
#[test]
fn a_dependencys_deprecated_function_warns_and_hover_says_why() {
    let Some(engine) = engine() else { return };
    let dir = folder("deprecated");
    write(&dir, "ledger/mod.toml", &a_manifest("ledger", ""));
    write(
        &dir,
        "ledger/scripts/ledger.pta",
        "pub component Ledger {\n    var held = 0\n\n    deprecated(\"use `count`\") pub fn tally() -> int {\n        return held\n    }\n\n    pub fn count() -> int {\n        return held\n    }\n}\n",
    );
    write(
        &dir,
        "game/mod.toml",
        &a_manifest("game", "ledger = \"^0.1\"\n"),
    );
    write(
        &dir,
        "game/scripts/clerk.pta",
        "component Clerk {\n    needs ledger: Ledger\n    var got = 0\n\n    on use(by: Player) {\n        got = ledger.tally()\n    }\n}\n",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let u = c.open(&dir.join("game/scripts/clerk.pta"));
    let d = c.diagnostics_until(&u, |d| d.iter().any(|x| x["code"] == "P0449"));
    let w = d.iter().find(|x| x["code"] == "P0449").unwrap();
    assert_eq!(w["severity"], 2, "a warning: {w:#}");
    assert!(errors(&d).is_empty(), "{d:#?}");
    let at = c.pos(&u, "tally()", 0, 2);
    let h = c.hover(&u, at);
    let md = h["contents"]["value"].as_str().unwrap_or("").to_string();
    assert!(md.contains("**Deprecated**: use `count`"), "{h:#}");
    assert_eq!(c.stop(), 0);
}

/// `if mod ` completes the mod's dependencies, an optional one first, a required one
/// saying its block always runs (P0623) [X5; crossmod-1 O, batch L].
#[test]
fn if_mod_completes_the_dependencies() {
    let Some(engine) = engine() else { return };
    let dir = folder("if-mod-complete");
    for id in ["pumps", "ledger"] {
        write(&dir, &format!("{id}/mod.toml"), &a_manifest(id, ""));
    }
    write(
        &dir,
        "pumps/scripts/pump.pta",
        "pub component Pump {\n    var primed = false\n}\n",
    );
    write(
        &dir,
        "ledger/scripts/ledger.pta",
        "pub component Ledger {\n    var held = 0\n}\n",
    );
    write(
        &dir,
        "game/mod.toml",
        &a_manifest(
            "game",
            "pumps = { version = \"^0.1\", optional = true }\nledger = \"^0.1\"\n",
        ),
    );
    write(
        &dir,
        "game/scripts/station.pta",
        "component Station {\n    var uses = 0\n\n    on use(by: Player) {\n        if mod pu {\n            uses += 1\n        }\n    }\n}\n",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let u = c.open(&dir.join("game/scripts/station.pta"));
    let at = c.pos(&u, "if mod pu", 0, 9);
    let items = c.completion(&u, at);
    let got: Vec<(String, String)> = items
        .iter()
        .map(|i| {
            (
                i["label"].as_str().unwrap_or("").to_string(),
                i["detail"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    assert_eq!(got.len(), 2, "{got:#?}");
    assert_eq!(got[0].0, "pumps", "the optional one first: {got:#?}");
    assert!(got[0].1.contains("optional"), "{got:#?}");
    assert_eq!(got[1].0, "ledger", "{got:#?}");
    assert!(got[1].1.contains("always runs"), "{got:#?}");
    assert_eq!(c.stop(), 0);
}

/// world-fill: `world.fill` hovers as a function that waits, with its failure, and
/// a mod that waits for one has no error in the editor (the crops' test-only mason,
/// `scripts/mason.pta`). Its signature carries `undo` since TIER-2 A6.
#[test]
fn a_fill_hovers_as_a_wait() {
    let Some(engine) = engine() else { return };
    let dir = folder("fill-hover");
    let m = dir.join("patina-crops");
    copy_test_mod("patina-crops", &m);
    let mut c = Client::start(Some(&engine), json!({}));
    let mason = c.open(&m.join("scripts/mason.pta"));
    assert!(errors(&c.diagnostics(&mason)).is_empty());
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    let at = c.pos(&mason, "fill(Area", 0, 1);
    let h = c.hover(&mason, at);
    let said = md(&h);
    assert!(
        said.contains(
            "fn World.fill(area: Area, with: Block, undo: bool = false) -> int fails FillError"
        ),
        "{h:#}"
    );
    assert!(said.contains("// waits"), "{h:#}");
    assert_eq!(c.stop(), 0);
}
