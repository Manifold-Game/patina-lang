//! Patina's lexer and parser.
//!
//! The parser ([`grammar::parse_file`]) builds a lossless syntax tree with error
//! recovery. It knows the core language and no host: a host's words (its kinds of
//! declaration, modifiers, contexts and triggers) are read by their shape, and the
//! checker asks the host's surface profile what they mean. So parsing, formatting
//! ([`format::format`], `patina fmt`) and an editor's syntax features need no host.

pub mod ast;
pub mod format;
pub mod grammar;
pub mod lex;
mod strings;
pub mod text;
pub mod tree;
pub mod words;

pub use grammar::{
    NOT_PATINA, Parse, SyntaxError as TreeSyntaxError, SyntaxFix, TOO_DEEP, is_reserved,
    parse_expr, parse_expr_at, parse_file,
};
pub use text::{LineCol, LineIndex, TextRange};
pub use tree::{
    COMPILER_STACK, MAX_NESTING, MAX_TREE_DEPTH, STAGE_STACK, SyntaxElement, SyntaxKind,
    SyntaxNode, SyntaxToken,
};

/// The language edition this parser reads: what a mod's interface names as the
/// edition its declarations are written in (`edition=2026`). One edition so far; a
/// later one that changes what text means gets a new name, and a reader says which it
/// reads.
pub const EDITION: &str = "2026";

/// The core's checkout (the `patina-lang` repository's root) that this crate was built
/// from: a path checkout, or the one cargo made of the commit a host pins. A host's
/// tests read the core's own files through it, such as the error codes its sources raise
/// or a test a decision names, when they check the two repositories together.
pub const CORE_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

#[cfg(test)]
#[path = "../tests/src/lib_test.rs"]
mod tests;
