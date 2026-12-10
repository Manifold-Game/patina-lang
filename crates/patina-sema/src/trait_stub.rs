//! The quick fix that writes a trait's missing function (P0425) [X3]: its signature,
//! as the trait declares it, with an empty body, as the last member of the struct or
//! unit that offers the trait. An editor offers it as a code action.
//!
//! The body is left empty on purpose. The language has no statement that says "not
//! written yet", and a body that faulted when run would hide the gap until play: an
//! empty body is fine for a function that gives nothing back, and for one that does,
//! the check says at once that it doesn't return, at the one place left to fill in.

use patina_syntax::{SyntaxKind as K, SyntaxNode, TextRange};

/// One of the mod's files, as the fix reads it: its path, its text and its tree.
pub type SourceFile<'a> = (&'a str, &'a str, &'a SyntaxNode);

/// The edit that adds `sig` (`fn name() -> string`, written as code) to the
/// declaration whose name is at `name` in `file`: where to insert, and the text.
/// `None` when the file, or a declaration with a closing brace there, isn't found.
pub fn edit(
    files: &[SourceFile<'_>],
    file: &str,
    name: TextRange,
    sig: &str,
) -> Option<(TextRange, String)> {
    let &(_, text, tree) = files.iter().find(|(p, ..)| *p == file)?;
    let decl = tree.descendants().into_iter().find(|n| {
        n.node(K::Name)
            .and_then(|m| m.tokens().next())
            .is_some_and(|t| t.range == name)
    })?;
    let tokens = decl.descendant_tokens();
    let close = tokens.iter().rev().find(|t| t.text == "}")?;
    let open = tokens.iter().find(|t| t.text == "{")?;
    let at = close.range.start as usize;
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..at];
    let empty = tokens.iter().all(|t| {
        t.range.start <= open.range.start
            || t.range.start >= close.range.start
            || t.text.trim().is_empty()
    });
    if before.trim().is_empty() {
        // `}` on a line of its own: the function goes on the lines above it, after a
        // blank line when the declaration has members.
        let inner = format!("{before}    ");
        let gap = if empty { "" } else { "\n" };
        let insert = format!("{gap}{inner}{sig} {{\n{inner}}}\n");
        let at = TextRange::new(line_start as u32, line_start as u32);
        return Some((at, insert));
    }
    // `{}` or `{ … }` on one line: the function on a line of its own inside, and the
    // `}` on the next, as indented as the declaration's line.
    let decl_start = decl.range.start as usize;
    let decl_line = text[..decl_start].rfind('\n').map_or(0, |i| i + 1);
    let outer: String = text[decl_line..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let inner = format!("{outer}    ");
    let insert = format!("\n{inner}{sig} {{\n{inner}}}\n{outer}");
    Some((TextRange::new(at as u32, at as u32), insert))
}
