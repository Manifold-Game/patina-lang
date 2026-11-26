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
#[path = "../tests/src/lib_test.rs"]
mod tests;
