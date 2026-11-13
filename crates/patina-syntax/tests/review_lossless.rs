//! Review 2026-11-11: the tree keeps every byte of *broken* input too.
//!
//! The corpus test in `grammar.rs` only parses files as they are written. A language
//! server parses files while they are being typed, so this takes every `.pta` file in
//! the repository, breaks it in seeded, repeatable ways (cut short, spans deleted, junk
//! inserted, lines moved, CRLF) and checks what must hold for any input at all: the
//! parser returns, the tree's text is the input, the tokens tile the input with no gap
//! or overlap, and every error points inside the file.

use std::path::{Path, PathBuf};

use patina_syntax::lex::lex;
use patina_syntax::{SyntaxNode, parse_expr, parse_file};

/// xorshift64*: small, seeded, the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

const JUNK: &[&str] = &[
    "(", ")", "[", "]", "{", "}", "\"", "\\", "\\\n", "\\\r\n", "\u{feff}", "\0", "\r", "\r\n",
    "\n", "@", "?.", ".", "=>", " div ", " step\n", " until\n", "//", "\"{", "}\"", "\"{\"", "{}",
    "1e9", "5x", "é", "日本", "\t", "..", "'", "#", "`", "\\u{41}", "\\q", " start ", " with ",
    "?", ",", ":", ";", " else ", " if ", "((((", "))))", "+ +", " return ", "sync()",
];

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

fn mutate(src: &str, rng: &mut Rng) -> String {
    let mut chars: Vec<char> = src.chars().collect();
    for _ in 0..1 + rng.below(3) {
        match rng.below(7) {
            0 => {
                let at = rng.below(chars.len() + 1);
                chars.truncate(at);
            }
            1 => {
                let at = rng.below(chars.len() + 1);
                let len = (1 + rng.below(40)).min(chars.len() - at);
                chars.drain(at..at + len);
            }
            2 | 3 => {
                let at = rng.below(chars.len() + 1);
                let junk = JUNK[rng.below(JUNK.len())];
                chars.splice(at..at, junk.chars());
            }
            4 => {
                let text: String = chars.iter().collect();
                let mut lines: Vec<&str> = text.split('\n').collect();
                if lines.len() > 1 {
                    let (a, b) = (rng.below(lines.len()), rng.below(lines.len()));
                    lines.swap(a, b);
                }
                chars = lines.join("\n").chars().collect();
            }
            5 => {
                let text: String = chars.iter().collect();
                chars = text.replace('\n', "\r\n").chars().collect();
            }
            _ => {
                let text: String = chars.iter().collect();
                let mut lines: Vec<&str> = text.split('\n').collect();
                let at = rng.below(lines.len());
                lines.insert(at, lines[at]);
                chars = lines.join("\n").chars().collect();
            }
        }
    }
    chars.into_iter().collect()
}

/// What holds for a tree of any input.
fn check_tree(tree: &SyntaxNode, src: &str, what: &str) {
    assert_eq!(tree.text(), src, "{what}: the tree's text is not the input");
    let mut pos = 0u32;
    for t in tree.descendant_tokens() {
        assert_eq!(t.range.start, pos, "{what}: a gap or overlap at {pos}");
        assert_eq!(
            t.range.len() as usize,
            t.text.len(),
            "{what}: a token's range and text disagree"
        );
        pos = t.range.end;
    }
    assert_eq!(pos as usize, src.len(), "{what}: the tokens stop early");
    assert!(
        tree.nesting_depth() <= patina_syntax::MAX_NESTING,
        "{what}: nested deeper than the limit"
    );
    assert!(
        tree.tree_depth() <= patina_syntax::MAX_TREE_DEPTH,
        "{what}: a node has too many ancestors"
    );
}

fn check(src: &str, what: &str) {
    let joined: String = lex(src).iter().map(|t| t.text.as_str()).collect();
    assert_eq!(joined, src, "{what}: the lexer dropped something");
    for (name, parse) in [("file", parse_file(src)), ("expr", parse_expr(src))] {
        let what = format!("{what} ({name})");
        check_tree(&parse.tree, src, &what);
        for e in &parse.errors {
            assert!(
                e.range.start <= e.range.end && e.range.end as usize <= src.len(),
                "{what}: an error outside the file: {e:?}"
            );
            assert!(!e.message.is_empty(), "{what}: an error with no message");
        }
    }
}

#[test]
fn every_script_broken_in_seeded_ways_keeps_every_byte() {
    let files = scripts();
    assert!(files.len() > 100, "found only {} scripts", files.len());
    let mut mutants = 0;
    for (i, path) in files.iter().enumerate() {
        let src = std::fs::read_to_string(path).unwrap();
        check(&src, &path.display().to_string());
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (i as u64 + 1));
        for k in 0..16 {
            let broken = mutate(&src, &mut rng);
            check(&broken, &format!("{} mutant {k}", path.display()));
            mutants += 1;
        }
    }
    assert!(mutants > 1600);
}

/// Inputs written to be awkward, one per kind of trouble the review found.
#[test]
fn awkward_inputs_keep_every_byte() {
    let cases: &[&str] = &[
        "",
        "\n",
        "\r\n",
        "\r",
        "\u{feff}",
        "\u{feff}component C {\n}\n",
        "// only a comment",
        "\"",
        "\"\\",
        "\"\\\n\"",
        "\"abc\\\r\ndef\"",
        "\"{\"",
        "\"}\"",
        "\"{{{{\"",
        "\"{pick(\"}\")} done\"",
        "\"a\\rb\\0c\\qd\\u{41}\\u{}\\u{110000}\\u{zz}\\u\"",
        "component C {\n on use() {\n  by.tell(\"Ten more!\"))\n }\n on other() { nope += 1 }\n}\n",
        "component C {\n on use() { clicks = 1] }\n}\n",
        "component C {\n on use(by Player) {\n  clicks += 1\n }\n}\n",
        "component C {\n on use() {\n  let step = 2\n  clicks += step\n  by.tell(\"x\")\n }\n}\n",
        "component C {\n fn f(who: Entity with Counter?) { }\n fn g(who: Entity? with Counter) { }\n}\n",
        "component C {\n on use() {\n  t\n   ?.cancel()\n  clicks = start div 2\n }\n let key = @base:brass_key// the key\n}\n",
        "component C {\n sync() var clicks = 0\n fn on(if: int) { let return = 5 }\n}\n",
        "component C {\n on use() { x = ((((((((1 }\n}\n",
        "component C {\n on use() { x = 1)))))))) }\n}\n",
        "}}}}\n))))\n]]]]\n",
        "{{{{\n((((\n[[[[\n",
        "component",
        "component C",
        "component C {",
        "component C { on",
        "component C { on use(",
        "component C { on use() {",
        "component C { on use() { if",
        "component C { on use() { match x {",
        "component C { on use() { wait first {",
        "enum E { a(x: int = ",
        "host fn",
        "host fn A.b(",
        "struct S: {",
        "extend a.b.c",
        "5x 1e9 20:00 8min 18m/s 1_000 .5 0x10 @ @a @a: @a:b/ @a:b//c @a:b.c.",
        "a\0b\u{1}c\u{7f}d\u{a0}e\u{2028}f\u{feff}g",
    ];
    for (i, src) in cases.iter().enumerate() {
        check(src, &format!("case {i}"));
        // The same text in a handler body and in an interpolation.
        check(
            &format!("component C {{\n on use() {{\n{src}\n }}\n}}\n"),
            &format!("case {i} in a body"),
        );
        check(
            &format!("x = \"{{{src}}}\"\n"),
            &format!("case {i} in text"),
        );
    }
}
