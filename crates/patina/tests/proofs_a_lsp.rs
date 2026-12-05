//! Decided rules of "Files and names" (docs/decisions.md) the language server shows,
//! driven over `patina lsp`'s stdin and stdout:
//!
//! - the language server runs the compiler on the stack every host gives it
//!   (`patina_syntax::COMPILER_STACK`), so code nested as deep as the language allows
//!   is checked there, through the parser and the checker, with no crash;
//! - hover shows the mod a dependency's name comes from, and its version [X1].

mod lsp_support;
use lsp_support::*;

use patina_syntax::MAX_NESTING;
use serde_json::{Value, json};

/// How deep the shapes nest: just under [`MAX_NESTING`], leaving the levels a body
/// and a statement already use (as `review_driver_depth.rs` does for the command line).
const DEEP: usize = MAX_NESTING - 8;

/// `levels` blocks, each opened by `open` on a line of its own, around `inner`.
fn nested(open: &str, levels: usize, inner: &str) -> String {
    format!(
        "{}{inner}\n{}",
        format!("{open}\n").repeat(levels),
        "}\n".repeat(levels)
    )
}

fn deep_mod(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
    let m = dir.join("deep");
    write(
        &m,
        "mod.toml",
        "[package]\nid = \"deep\"\nname = \"deep\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"deep.component.wasm\"\ndata_format = 1\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    write(
        &m,
        "scripts/deep.pta",
        &format!(
            "component Deep {{
    sync var n = 0
    fn go() {{
        {body}
    }}
    on use(other) {{
        go()
    }}
}}
"
        ),
    );
    m
}

/// The language server checks code nested to the language's limit on its own
/// thread, sized as every host's (16 MiB), and answers: a deep `if`, a deep loop
/// that waits, and a deep `match`, each with no error, and then one level past the
/// limit, which is an error at the place, not a crash [decided under the owner's
/// delegation, 2026-11-21].
#[test]
fn the_language_server_checks_the_deepest_code_on_the_compilers_stack() {
    let Some(engine) = engine() else { return };
    let dir = folder("proofs-a-deep");
    let shapes = [
        nested("if n >= 0 {", DEEP, "n += 1"),
        nested("while n < 3 {\nwait 1s", DEEP, "n += 1"),
        format!(
            "{}n += 1\n{}",
            "match n {\n0 => {\n".repeat(DEEP / 2),
            "}\nelse => {}\n}\n".repeat(DEEP / 2)
        ),
    ];
    let m = deep_mod(&dir, &shapes[0]);
    let mut c = Client::start(Some(&engine), json!({}));
    let u = c.open(&m.join("scripts/deep.pta"));
    let d = c.diagnostics(&u);
    assert!(errors(&d).is_empty(), "deep ifs check: {d:#?}");
    for shape in &shapes[1..] {
        let text = c.text(&u).to_string();
        let start = text.find("    fn go() {\n        ").unwrap() + "    fn go() {\n        ".len();
        let end = text.find("    }\n    on use").unwrap();
        let mut next = text.clone();
        next.replace_range(start..end, &format!("{shape}\n"));
        c.change(&u, &next);
        let d = c.diagnostics(&u);
        assert!(errors(&d).is_empty(), "{d:#?}");
    }
    // Past the limit: an error, and the server still answers.
    let past = nested("if n >= 0 {", MAX_NESTING + 40, "n += 1");
    let text = c.text(&u).to_string();
    let start = text.find("    fn go() {\n        ").unwrap() + "    fn go() {\n        ".len();
    let end = text.find("    }\n    on use").unwrap();
    let mut next = text.clone();
    next.replace_range(start..end, &format!("{past}\n"));
    c.change(&u, &next);
    let d = c.diagnostics(&u);
    let codes: Vec<&str> = errors(&d)
        .iter()
        .filter_map(|e| e["code"].as_str())
        .collect();
    assert!(codes.contains(&"P0102"), "{d:#?}");
    assert_eq!(c.stop(), 0, "the server ends as asked: no crash");
}

/// Hover on a name a dependency declares says the mod it is from and its version
/// [X1]: `Cooldown` and `CooldownPer` are base-logic's.
#[test]
fn hover_names_a_dependencys_mod_and_version() {
    let Some(engine) = engine() else { return };
    let dir = folder("proofs-a-origin");
    let m = dir.join("game");
    write(
        &m,
        "mod.toml",
        "[package]\nid = \"game\"\nname = \"game\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"game.component.wasm\"\ndata_format = 1\n\n[deps]\nbase-logic = \"^0.5\"\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    write(&m, "assets.txt", &read("examples/assets.txt"));
    write(
        &m,
        "scripts/gate.pta",
        "component Gate {
    needs cool: Cooldown
    var n = 0

    on use(by: Player) {
        let per = CooldownPer.everyone
        if cool.ready_for(entity) {
            n += 1
        }
    }
}
",
    );
    let version =
        std::fs::read_to_string(base_packs(&["base-logic"]).last().unwrap().join("mod.toml"))
            .unwrap()
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("version")
                    .and_then(|r| r.trim().strip_prefix('='))
                    .map(|v| v.trim().trim_matches('"').to_string())
            })
            .unwrap();
    let mut c = Client::start(
        Some(&engine),
        json!({ "with": base_packs(&["base-logic"]) }),
    );
    let u = c.open(&m.join("scripts/gate.pta"));
    let d = c.diagnostics(&u);
    assert!(errors(&d).is_empty(), "{d:#?}");
    let md = |h: &Value| h["contents"]["value"].as_str().unwrap_or("").to_string();
    let want = format!("From `base-logic` {version}");
    // A local of a dependency's enum.
    let h = c.hover(&u, c.pos(&u, "per =", 0, 1));
    assert!(md(&h).contains(&want), "{h:#}");
    // A dependency's component, where a need names it.
    let h = c.hover(&u, c.pos(&u, "Cooldown", 0, 1));
    assert!(md(&h).contains(&want), "{h:#}");
    assert_eq!(c.stop(), 0);
}
