//! `patina lsp`'s semantic tokens (`textDocument/semanticTokens/full` and `/range`):
//! labels, which the editor dims [R1; decisions, "Labels are dimmed"], enum values,
//! which have their own colour [M5], and the host's words (`component`, `sync`), told
//! apart from the words around them.

mod lsp_support;
use lsp_support::*;

use serde_json::{Value, json};

const COLOURS: &str = "enum Phase { waiting, playing was started, done }
enum Move {
    go(speed: Phase, steps: int)
    stop
}

component Colours {
    var phase = Phase.waiting
    var n = 0

    fn total(base: int, extra: int, more: int) -> int => base + extra + more

    fn walk(m: Move) -> int => match m {
        .go(speed: .done, steps: s) => s
        else => 0
    }

    on use(other) {
        phase = .playing
        n = total(1, extra: 2, more: 3)
        if phase == Phase.done { n = walk(Move.go(.waiting, steps: 4)) }
    }
}
";

/// The tokens an answer gives, each as the word it covers, its type and its
/// modifiers by the legend's names.
fn decoded(text: &str, answer: &Value, legend: &Value) -> Vec<(String, String, Vec<String>)> {
    let data: Vec<u64> = answer["data"]
        .as_array()
        .unwrap_or_else(|| panic!("no data: {answer:#}"))
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(data.len() % 5, 0, "{data:?}");
    let lines: Vec<&str> = text.split('\n').collect();
    let types = legend["tokenTypes"].as_array().unwrap();
    let modifiers = legend["tokenModifiers"].as_array().unwrap();
    let (mut line, mut start) = (0usize, 0usize);
    let mut out = Vec::new();
    for t in data.chunks(5) {
        if t[0] > 0 {
            line += t[0] as usize;
            start = 0;
        }
        start += t[1] as usize;
        // The text is ASCII: a UTF-16 unit is a byte.
        let word = lines[line][start..start + t[2] as usize].to_string();
        let ty = types[t[3] as usize].as_str().unwrap().to_string();
        let mods = (0..modifiers.len())
            .filter(|b| t[4] & (1 << b) != 0)
            .map(|b| modifiers[b].as_str().unwrap().to_string())
            .collect();
        out.push((word, ty, mods));
    }
    out
}

fn token(word: &str, ty: &str, declared: bool) -> (String, String, Vec<String>) {
    let mods = if declared {
        vec!["declaration".to_string()]
    } else {
        Vec::new()
    };
    (word.to_string(), ty.to_string(), mods)
}

/// Every label, every enum value and every host word of a script, in order, and
/// nothing else: the `component` that declares it; a
/// case where its enum declares it, an old name in its `was`, a `.case`, a case named
/// in full, a case in a pattern; a call's labels and a pattern's. A parameter's name
/// where it is declared, a type's name and an enum's own are not.
fn colours_wanted() -> Vec<(String, String, Vec<String>)> {
    let e = |w: &str| token(w, "enumMember", false);
    let d = |w: &str| token(w, "enumMember", true);
    let l = |w: &str| token(w, "label", false);
    vec![
        d("waiting"),
        d("playing"),
        e("started"),
        d("done"),
        d("go"),
        d("stop"),
        token("component", "keyword", false),
        e("waiting"),
        e("go"),
        l("speed"),
        e("done"),
        l("steps"),
        e("playing"),
        l("extra"),
        l("more"),
        e("done"),
        e("go"),
        e("waiting"),
        l("steps"),
    ]
}

#[test]
fn labels_and_enum_values_are_their_own_tokens() {
    let Some(engine) = engine() else { return };
    let dir = folder("tokens");
    let m = example_mod(&dir, "01-door");
    write(&m, "scripts/colours.pta", COLOURS);
    let mut c = Client::start(Some(&engine), json!({}));
    let provider = c.capabilities["semanticTokensProvider"].clone();
    let legend = provider["legend"].clone();
    assert_eq!(
        legend,
        json!({
            "tokenTypes": ["label", "enumMember", "keyword"],
            "tokenModifiers": ["declaration"]
        })
    );
    assert_eq!(provider["full"], true);
    assert_eq!(provider["range"], true);
    let u = c.open(&m.join("scripts/colours.pta"));
    let d = c.diagnostics(&u);
    assert!(errors(&d).is_empty(), "it builds: {d:#?}");
    let full = c.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": u } }),
    )["result"]
        .clone();
    assert_eq!(decoded(COLOURS, &full, &legend), colours_wanted());

    // A range gives the tokens that start in it, relative to the first of them.
    let from = c.pos(&u, "on use", 0, 0);
    let to = c.pos(&u, "if phase", 0, 0);
    let some = c.request(
        "textDocument/semanticTokens/range",
        json!({ "textDocument": { "uri": u }, "range": { "start": from, "end": to } }),
    )["result"]
        .clone();
    let data = some["data"].as_array().unwrap();
    assert_eq!(data.len(), 3 * 5, "{some:#}");
    // `.playing` is the first: its line from the top, its character from the start.
    assert_eq!(data[0], c.pos(&u, ".playing", 0, 1)["line"]);
    assert_eq!(data[1], c.pos(&u, ".playing", 0, 1)["character"]);

    // An edited text is read as it is now: a case added is coloured at once.
    let edited = COLOURS.replace(
        "phase = .playing",
        "phase = .playing\n        phase = .done",
    );
    c.change(&u, &edited);
    let full = c.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": u } }),
    )["result"]
        .clone();
    let words: Vec<String> = decoded(&edited, &full, &legend)
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(
        words.iter().filter(|w| *w == "done").count(),
        4,
        "{words:?}"
    );
}

/// Without an engine, in no mod, the tree alone says the same of this file: its
/// labels, its `.case`s and a case named in full of an enum the file declares.
#[test]
fn a_file_in_no_mod_is_coloured_from_its_tree() {
    let dir = folder_outside("tokens-alone");
    let path = dir.join("colours.pta");
    write(&dir, "colours.pta", COLOURS);
    let mut c = Client::start(None, json!({}));
    let legend = c.capabilities["semanticTokensProvider"]["legend"].clone();
    let u = c.open(&path);
    let full = c.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": u } }),
    )["result"]
        .clone();
    assert_eq!(decoded(COLOURS, &full, &legend), colours_wanted());
}

/// The host's words, known by where they stand: a declaration's word, a modifier, a
/// context block, a trigger family, a trigger option and a var clause. In no mod,
/// the tree alone says them.
#[test]
fn the_host_s_words_are_keywords_by_where_they_stand() {
    const WORDS: &str = "client component Lamp {
    sync(owner) var lit = false
    var heat = 0.0 merge .mean

    on request flip(by: Player) {
        server { lit = true }
    }

    on every 20t, chance: 0.5 {
        lit = false
    }
}
";
    let dir = folder_outside("tokens-words");
    let path = dir.join("words.pta");
    write(&dir, "words.pta", WORDS);
    let mut c = Client::start(None, json!({}));
    let legend = c.capabilities["semanticTokensProvider"]["legend"].clone();
    let u = c.open(&path);
    let full = c.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": u } }),
    )["result"]
        .clone();
    let keywords: Vec<String> = decoded(WORDS, &full, &legend)
        .into_iter()
        .filter(|t| t.1 == "keyword")
        .map(|t| t.0)
        .collect();
    assert_eq!(
        keywords,
        [
            "client",
            "component",
            "sync",
            "merge",
            "request",
            "server",
            "chance"
        ]
    );
}
