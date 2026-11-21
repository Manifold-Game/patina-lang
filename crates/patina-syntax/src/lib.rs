//! Patina's lexer and parsers.
//!
//! Two parsers live here while the compiler grows (docs/compiler-architecture.md,
//! "Crate layout"):
//!
//! - the **tree parser** ([`grammar::parse_file`]): lossless syntax trees with error
//!   recovery, which the compiler uses. It covers the language rung by rung;
//! - the **recogniser** ([`parse`]): says whether a file fits all of docs/grammar.md,
//!   where it first doesn't, and which constructs it used. The corpus runner's gap
//!   report uses it until the tree parser covers the corpus, and then it goes.
//!
//! The formatter ([`format::format`], `patina fmt`) reads files with the tree parser.

pub mod ast;
pub mod format;
pub mod grammar;
pub mod lex;
pub mod lexer;
pub mod parser;
mod strings;
pub mod text;
pub mod tree;

pub use grammar::{
    NOT_PATINA, Parse, SyntaxError as TreeSyntaxError, TOO_DEEP, is_reserved, parse_expr,
    parse_expr_at, parse_file,
};
pub use parser::Mode;
pub use text::{LineCol, LineIndex, TextRange};
pub use tree::{
    COMPILER_STACK, MAX_NESTING, MAX_TREE_DEPTH, STAGE_STACK, SyntaxElement, SyntaxKind,
    SyntaxNode, SyntaxToken,
};

/// Where and why parsing stopped.
#[derive(Clone, Debug)]
pub struct SyntaxError {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

/// What a successful parse saw.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    /// Constructs used, one entry per use (`item.component`, `wait.first`…).
    pub features: Vec<&'static str>,
}

/// Parses `src` as a whole file or as a design fragment.
pub fn parse(src: &str, mode: Mode) -> Result<Parsed, SyntaxError> {
    let toks = lexer::lex(src).map_err(|e| SyntaxError {
        line: e.line,
        col: e.col,
        message: e.message,
    })?;
    let (r, features) = parser::Parser::new(&toks, mode).parse();
    r.map(|()| Parsed { features }).map_err(|e| SyntaxError {
        line: e.line,
        col: e.col,
        message: e.message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(src: &str) {
        if let Err(e) = parse(src, Mode::File) {
            panic!("{}:{}: {}\n{src}", e.line, e.col, e.message);
        }
    }

    #[test]
    fn door() {
        ok(
            "component LockedDoor {\n    needs hinge: Hinge\n    let key = @base:brass_key\n\n    on use(player: Player) {\n        if player.inventory.has(key) { hinge.toggle() } else { player.tell(\"It's locked.\") }\n    }\n}\n",
        );
    }

    #[test]
    fn units_and_ranges() {
        ok(
            "component T {\n    let swing = 90deg\n    let speed = 18m/s\n    let density: 0.0..0.2 = 0.02\n    let size: 0..100 step 5 = 20\n    on every ~8min { wait 0.6s }\n}\n",
        );
    }

    #[test]
    fn method_chain_and_match_arms() {
        ok(
            "gizmo for Hinge {\n    on draw(selected: bool) {\n        handle.arc(around: p, axis: .up)\n            .drag(sets: open_angle)\n        match phase {\n            .waiting => go()\n            .playing => stop()\n            else => {}\n        }\n    }\n}\n",
        );
    }

    fn bad(src: &str) {
        assert!(parse(src, Mode::File).is_err(), "should not parse:\n{src}");
    }

    #[test]
    fn rejected_syntax_is_refused() {
        bad("def on_use(player):\n    pass\n"); // Python style
        bad("component C {\n    on use() {\n        for (i = 0; i < 3; i += 1) { }\n    }\n}\n"); // C-style for
        bad("component C {\n    let = 5\n}\n");
        bad("component C {\n    on use() { let x = 8 min }\n}\n"); // units are glued
        bad("component C {\n    on use() { x++ }\n}\n"); // no ++ [C6]
        bad("component C {\n    on use() { … }\n}\n"); // … only in fragments
    }

    #[test]
    fn every_example_script_parses() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scripts");
        let mut n = 0;
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if !p.ends_with("mistakes") {
                        stack.push(p);
                    }
                } else if p.extension().is_some_and(|x| x == "pta") {
                    let src = std::fs::read_to_string(&p).unwrap();
                    if let Err(e) = parse(&src, Mode::File) {
                        panic!("{}:{}:{}: {}", p.display(), e.line, e.col, e.message);
                    }
                    n += 1;
                }
            }
        }
        assert!(n >= 20, "found only {n} scripts");
    }

    #[test]
    fn fragment_with_ellipsis() {
        parse(
            "block Nightbloom {\n    on use(player: Player) { … }\n}\nblock.position\n",
            Mode::Fragment,
        )
        .unwrap();
    }
}
