//! Patina's formatter: one style, no settings. `patina fmt` runs it over files; the
//! language server calls [`format()`].
//!
//! It reads a file with the lossless tree parser and prints the same tokens again,
//! keeping the author's line breaks (it never joins lines) and making everything within
//! a line canonical. The rules, where each comes from, and the calls the decisions left
//! open are in the formatter's spec (`specs/tools-fmt.md` of the design review); each is
//! named here by its number there:
//!
//! - **R1** a call with three or more labelled arguments keeps its author's form, on one
//!   line or one argument per line (with a trailing comma), and goes one per line once
//!   it runs past the width (decisions.md, "Events and functions"; the owner,
//!   2026-11-21);
//! - **R2** a `match`'s arrows line up, in runs that a much wider arm breaks (the owner,
//!   2026-11-21, after gofmt); **R3** once one arm needs braces, every arm gets them
//!   (decisions.md, O1);
//! - **R4** four spaces a level, one more for a line that goes on from the one above;
//! - **R5** an end-of-line comment (a setting's tooltip, E6) stays on its line, after the
//!   same code, and keeps its column;
//! - **R6** spacing within a line; **R7** at most one blank line, none just inside
//!   brackets; **R8** no trailing spaces, one line end at the end.
//!
//! Three promises, each tested:
//!
//! 1. A file that does not parse is not formatted: [`FormatError::Syntax`] says why.
//! 2. Meaning never changes. The output is parsed again and its tree compared with the
//!    input's, ignoring only whitespace and what the rules above may change; a
//!    difference is [`FormatError::Refused`] and the file is left as it was.
//! 3. Formatting twice is formatting once.

use std::fmt;

use crate::grammar::parse_file;
use crate::text::LineIndex;

mod flat;
mod print;
mod rules;
mod verify;

/// Why a file was left as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// The file has a syntax error (the first one): it is not formatted until it parses.
    Syntax {
        line: u32,
        col: u32,
        message: String,
    },
    /// The formatter would have changed what the file means. A bug in the formatter:
    /// the file is left as it was, and the message says where.
    Refused {
        line: u32,
        col: u32,
        message: String,
    },
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::Syntax { line, col, message } => {
                write!(
                    f,
                    "{line}:{col}: not formatted, it has a syntax error: {message}"
                )
            }
            FormatError::Refused { line, col, message } => write!(
                f,
                "{line}:{col}: not formatted: the formatter would have changed what the code means ({message}); this is a bug in the formatter"
            ),
        }
    }
}

impl std::error::Error for FormatError {}

/// The file formatted, or why it is left as it is.
pub fn format(src: &str) -> Result<String, FormatError> {
    let parse = parse_file(src);
    if let Some(e) = parse.errors.first() {
        let at = LineIndex::new(src).line_col(e.range.start);
        return Err(FormatError::Syntax {
            line: at.line,
            col: at.col,
            message: e.message.clone(),
        });
    }
    let mut flat = flat::flatten(&parse.tree);
    rules::apply(&mut flat);
    let mut printed = print::print(&flat, src);
    // R1 past the width: a call on one line that runs past it goes one argument per
    // line, the outermost first; the file is laid out again until none does. Each
    // round breaks at least one call, so it ends.
    loop {
        let wide = rules::too_wide(&flat, &printed.line_of, &printed.width);
        if wide.is_empty() {
            break;
        }
        rules::break_calls(&mut flat, &wide);
        printed = print::print(&flat, src);
    }
    let out = printed.text;
    let again = parse_file(&out);
    let refused = |at: u32, message: String| {
        let at = LineIndex::new(&out).line_col(at);
        FormatError::Refused {
            line: at.line,
            col: at.col,
            message,
        }
    };
    if let Some(e) = again.errors.first() {
        return Err(refused(
            e.range.start,
            format!("its output would not parse: {}", e.message),
        ));
    }
    if let Some((at, why)) = verify::differ(&parse.tree, &again.tree) {
        return Err(refused(at, why));
    }
    Ok(out)
}

/// Whether two files read the same to the check [`format`] makes before it returns
/// (both must parse). For testing that check.
#[doc(hidden)]
pub fn same_meaning(before: &str, after: &str) -> bool {
    let (a, b) = (parse_file(before), parse_file(after));
    a.errors.is_empty() && b.errors.is_empty() && verify::differ(&a.tree, &b.tree).is_none()
}

/// Whether `src` is formatted already.
pub fn is_formatted(src: &str) -> Result<bool, FormatError> {
    format(src).map(|out| out == src)
}
