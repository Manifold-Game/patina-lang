//! Review 2026-11-11, SY10: classing line breaks is one pass.
//!
//! For each line break the lexer scanned forward to the next token that is code and
//! backward over every break it had already classed, so a run of blank or comment lines
//! cost the square of its length: 20,000 comment lines after a small script took over
//! six seconds, paid again on every keystroke in a language server.
//!
//! Two tests: the long runs finish, and the one-pass classer gives the classes the
//! rules give, checked against the rules written out the slow, obvious way.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use patina_syntax::lex::lex;
use patina_syntax::{SyntaxKind as K, SyntaxToken};

/// Lexing must finish within this. One pass takes a second or two in a debug build
/// for the inputs below; the old code needed minutes for the first of them.
const LIMIT: Duration = Duration::from_secs(60);

fn lexes_in_time(name: &'static str, src: String) {
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let tokens = lex(&src);
        let joined: usize = tokens.iter().map(|t| t.text.len()).sum();
        let _ = done.send(joined == src.len());
    });
    match wait.recv_timeout(LIMIT) {
        Ok(whole) => assert!(whole, "{name}: the lexer dropped something"),
        Err(_) => panic!("{name}: not lexed within {LIMIT:?}"),
    }
}

#[test]
fn long_runs_of_lines_that_are_not_code_are_lexed_in_one_pass() {
    let n = 200_000;
    let head =
        "component Counter {\n    sync var clicks = 0\n    on use() {\n        clicks += 1\n";
    let tail = "    }\n}\n";
    let run = |line: &str| format!("{head}{}{tail}", line.repeat(n));
    lexes_in_time("comment lines", run("        // a comment line\n"));
    lexes_in_time("blank lines", run("\n"));
    lexes_in_time("blank lines, CRLF", run("\r\n"));
    lexes_in_time("indented blank lines", run("    \n"));
    // A run before a line that starts with `.`: each break looks ahead at that line.
    lexes_in_time(
        "blank lines before a chained call",
        format!(
            "{head}        a{}            .b(c, d, e, f, g, h)\n{tail}",
            "\n".repeat(n)
        ),
    );
    lexes_in_time(
        "comment lines before a match arm",
        format!(
            "{head}        a{}            .b => c\n{tail}",
            "// x\n".repeat(n)
        ),
    );
    // Runs the other rules class: inside brackets, after an operator.
    lexes_in_time(
        "blank lines in brackets",
        format!("{head}        f({}1)\n{tail}", "\n".repeat(n)),
    );
    lexes_in_time(
        "blank lines after an operator",
        format!("{head}        a +{}1\n{tail}", "\n".repeat(n)),
    );
    lexes_in_time("only line breaks", "\n".repeat(n));
    lexes_in_time("only comments", "// x\n".repeat(n));
}

/// The lexer's rules for a line break, written out the slow way: for each break, look
/// back and ahead as far as it takes. This is what the one-pass classer must match.
fn by_the_rules(tokens: &[SyntaxToken]) -> Vec<K> {
    // Before classing, every line break is a `Newline`.
    let mut kinds: Vec<K> = tokens
        .iter()
        .map(|t| {
            if t.kind == K::LineBreak {
                K::Newline
            } else {
                t.kind
            }
        })
        .collect();
    let code = |k: K| !matches!(k, K::Whitespace | K::Comment | K::Newline | K::LineBreak);
    const CONTINUES: &[&str] = &[
        "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "&&", "||", "??", "..", "=",
        "+=", "-=", "*=", "/=", "=>", "->", ",", ".", "?.",
    ];
    let mut open: Vec<&str> = Vec::new();
    for i in 0..tokens.len() {
        let text = tokens[i].text.as_str();
        if kinds[i] == K::Punct {
            match text {
                "(" | "[" | "{" => open.push(text),
                ")" if open.last() == Some(&"(") => {
                    open.pop();
                }
                "]" if open.last() == Some(&"[") => {
                    open.pop();
                }
                "}" => {
                    if let Some(at) = open.iter().rposition(|o| *o == "{") {
                        open.truncate(at);
                    }
                }
                _ => {}
            }
        }
        if kinds[i] != K::Newline {
            continue;
        }
        let prev = (0..i).rev().find(|&j| code(kinds[j]));
        let next = (i + 1..tokens.len()).find(|&j| code(kinds[j]));
        // Nothing before it, or a statement end already stands since the last code.
        let ended = (0..i)
            .rev()
            .find(|&j| kinds[j] == K::Newline || code(kinds[j]))
            .is_none_or(|j| kinds[j] == K::Newline);
        if ended {
            kinds[i] = K::LineBreak;
            continue;
        }
        let prev = &tokens[prev.expect("code before it")];
        if prev.is_unclosed_text() {
            while matches!(open.last(), Some(&"(") | Some(&"[")) {
                open.pop();
            }
            continue;
        }
        let in_brackets = matches!(open.last(), Some(&"(") | Some(&"["));
        let after_operator = prev.kind == K::Punct && CONTINUES.contains(&prev.text.as_str());
        let next_tok = next.map(|j| &tokens[j]);
        let leads =
            next_tok.is_some_and(|t| t.kind == K::Punct && LEADS.contains(&t.text.as_str()));
        let chained = next_tok
            .is_some_and(|t| t.kind == K::Punct && CHAINS.contains(&t.text.as_str()))
            && prev.text != "{"
            && !{
                // A `=>` outside brackets on that line makes it a match arm.
                let mut depth = 0i32;
                let mut arrow = false;
                for t in &tokens[next.unwrap()..] {
                    match (t.kind, t.text.as_str()) {
                        (K::Newline | K::LineBreak, _) => break,
                        (K::Punct, "(" | "[" | "{") => depth += 1,
                        (K::Punct, ")" | "]" | "}") => depth -= 1,
                        (K::Punct, "=>") if depth == 0 => {
                            arrow = true;
                            break;
                        }
                        _ => {}
                    }
                }
                arrow
            };
        if in_brackets || after_operator || leads || chained {
            kinds[i] = K::LineBreak;
        }
    }
    kinds
}

/// Punctuation that, starting a line, continues the line above.
const LEADS: &[&str] = &["&&", "||", "??"];
/// Punctuation that, starting a line, chains onto the line above unless the line is a
/// match arm.
const CHAINS: &[&str] = &[".", "?."];

fn scripts() -> Vec<PathBuf> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut stack = vec![
        here.join("../../examples"),
        here.join("../../tests/mods"),
        here.join("../patina-manifold/prelude"),
    ];
    let mut out = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "pta") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn same_as_the_rules(src: &str, what: &str) {
    let tokens = lex(src);
    let got: Vec<K> = tokens.iter().map(|t| t.kind).collect();
    let want = by_the_rules(&tokens);
    if got != want {
        let at = got.iter().zip(&want).position(|(a, b)| a != b).unwrap();
        let line = src[..tokens[at].range.start as usize].matches('\n').count() + 1;
        panic!(
            "{what}: the line break ending line {line} is {:?}, the rules say {:?}",
            got[at], want[at]
        );
    }
}

#[test]
fn every_line_break_is_classed_as_the_rules_say() {
    let files = scripts();
    assert!(files.len() > 100, "found only {} scripts", files.len());
    let mut breaks = 0;
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        let what = path.display().to_string();
        same_as_the_rules(&src, &what);
        same_as_the_rules(&src.replace('\n', "\r\n"), &format!("{what} (CRLF)"));
        // The same script with its lines spread out, doubled up and cut about.
        same_as_the_rules(
            &src.replace('\n', "\n\n   \n// between\n"),
            &format!("{what} (spread)"),
        );
        same_as_the_rules(&src.replace(' ', "\n"), &format!("{what} (a word a line)"));
        same_as_the_rules(
            &src.replace('(', "(\n").replace(')', "\n)"),
            &format!("{what} (brackets)"),
        );
        same_as_the_rules(
            &src.replace(')', "").replace('"', ""),
            &format!("{what} (unclosed)"),
        );
        same_as_the_rules(
            &src.replace("\n", "\"\n\n"),
            &format!("{what} (text left open)"),
        );
        breaks += src.matches('\n').count();
    }
    assert!(breaks > 3000, "only {breaks} lines");
    for src in [
        "",
        "\n\n\n",
        "a\n\n\nb\n",
        "a +\n\n// c\n\nb\n",
        "f(\n\n1,\n\n2\n\n)\n\n",
        "a\n\n  .b()\n\n  .c => d\n",
        "{\n.a\n}\n",
        "x = \"open\n\n\ny = (\"open\n\nz\n",
        "a\n&& b\n|| c\n?? d\n",
        "a)\n]\n}\nb\n",
    ] {
        same_as_the_rules(src, src);
    }
}
