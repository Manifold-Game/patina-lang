//! An interface's marks: what it says of a declaration beyond the declaration itself,
//! written before it as syntax (`@computes_only @waits pub fn open()`, [`ast::Mark`])
//! [X6; the mod-interfaces proposal, design 1].
//!
//! The core's marks:
//!
//! - `@computes_only`: the function and everything it calls change nothing [H3].
//! - `@waits`: the function waits, so a dependent's call waits with it [M3].
//! - `@key(ns:name)`: a per-handle unit's type key, which a dependent asks a found
//!   unit by [X5].
//! - `@reads(…)` and `@changes(…)`: what a function reads and changes, in a released
//!   interface ([`crate::effects`]); a dependent never reads them.
//! - `@default`: a trait's function has a default, which runs in the trait's own mod,
//!   so an offerer may leave it out. The default's code stays with that mod.
//!
//! A host adds its own (Manifold's `@predicted`) in its profile's `marks`
//! ([`crate::surface::Words::fn_marks`]). A mark is written only in an interface: in a
//! mod's own scripts the checker works each out of the code, and one written there is
//! refused ([`in_scripts`], P0234).

use std::collections::BTreeMap;

use patina_syntax::{SyntaxKind as K, SyntaxNode, ast};

use crate::Diagnostic;

/// `@computes_only`: the function changes nothing, nor does anything it calls [H3].
pub const COMPUTES_ONLY: &str = "computes_only";

/// `@waits`: the function waits, so a dependent's call must wait with it [M3, X4].
pub const WAITS: &str = "waits";

/// `@key(ns:name)`: a per-handle unit's type key [X5].
pub const KEY: &str = "key";

/// `@reads(…)`: what a function reads, in a released interface [Q40].
pub const READS: &str = "reads";

/// `@changes(…)`: what a function changes, in a released interface [Q40].
pub const CHANGES: &str = "changes";

/// `@default`: a trait's function has a default, served by the trait's own mod; an
/// offerer of another mod may leave it out [X3; stage 39, the owner's decision,
/// 2026-12-09].
pub const DEFAULT: &str = "default";

/// The marks the core gives meaning to, whatever the host.
pub const CORE: &[&str] = &[COMPUTES_ONLY, WAITS, KEY, READS, CHANGES, DEFAULT];

/// The words of the marks before `node` (an item or a member), in order.
pub fn words(node: &SyntaxNode) -> Vec<String> {
    ast::marks(node).map(|m| m.word().to_string()).collect()
}

/// The marks of every declaration in `tree` that has some, by where its name starts:
/// how a dependent reads a function's marks back from its signature's name.
pub fn by_name(tree: &SyntaxNode) -> BTreeMap<u32, Vec<String>> {
    let mut out = BTreeMap::new();
    for node in tree.descendants() {
        if ast::marks(node).next().is_none() {
            continue;
        }
        if let Some(name) = node.node(K::Name) {
            out.insert(name.range.start, words(node));
        }
    }
    out
}

/// What `@key(…)` before `node` names, when it has one.
pub fn key(node: &SyntaxNode) -> Option<String> {
    ast::marks(node)
        .find(|m| m.word() == KEY)
        .and_then(|m| m.args().into_iter().next())
}

/// The type key the interface `tree` names for its `pub` per-handle unit `name`
/// (`@key(belts:conveyor) pub block Conveyor { }`), of a kind whose word is one of
/// `words` (the profile's `kind_words(KindClass::PerHandle)`); `None` when it names
/// none (an interface written before keys were).
pub fn handle_key(tree: &SyntaxNode, name: &str, words: &[&str]) -> Option<String> {
    let sf = ast::SourceFile::cast(tree)?;
    sf.kind_items()
        .filter(|k| k.word().is_some_and(|w| words.contains(&w.text.as_str())))
        .find(|k| k.name().is_some_and(|n| n.text == name))
        .and_then(|k| key(k.syntax()))
}

/// P0234 for each mark in a mod's own script: the checker works out what a mark
/// says from the code, so a script doesn't write one.
pub fn in_scripts(tree: &SyntaxNode) -> Vec<Diagnostic> {
    tree.descendants()
        .into_iter()
        .filter(|n| n.kind == K::Mark)
        .map(|n| {
            let word = ast::Mark::cast(n).map_or("", |m| m.word());
            Diagnostic::error(
                "P0234",
                n.range,
                format!("`@{word}` is a mark, which only an interface writes"),
            )
            .help(
                "a mod's interface says what the compiler works out of its code; take the mark out, and the build writes what it says",
            )
        })
        .collect()
}

/// The marks a line of an interface starts with, and the rest of the line:
/// `(["computes_only"], "pub fn f()")` of `    @computes_only pub fn f()`. Text
/// only, for readers that compare an interface line by line ([`crate::grade`]).
pub fn split_line(line: &str) -> (Vec<String>, &str) {
    let mut rest = line.trim_start();
    let mut marks = Vec::new();
    while let Some(after) = rest.strip_prefix('@') {
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if end == 0 {
            break;
        }
        let mut consumed = end;
        if after[end..].starts_with('(') {
            match after[end..].find(')') {
                Some(close) => consumed = end + close + 1,
                None => break,
            }
        }
        marks.push(after[..consumed].to_string());
        rest = after[consumed..].trim_start();
    }
    (marks, rest)
}

/// `text` without the marks whose word is one of `words` (`@reads(…)` and
/// `@changes(…)`, which grading ignores): each taken off its line, and a line that
/// held only such marks dropped.
pub fn without(text: &str, words: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (marks, rest) = split_line(line);
        let word = |m: &str| m.split('(').next().unwrap_or("").to_string();
        if !marks.iter().any(|m| words.contains(&word(m).as_str())) {
            out.push_str(line);
            continue;
        }
        let kept: Vec<&String> = marks
            .iter()
            .filter(|m| !words.contains(&word(m).as_str()))
            .collect();
        if kept.is_empty() && rest.trim().is_empty() {
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        out.push_str(indent);
        for m in kept {
            out.push('@');
            out.push_str(m);
            out.push(' ');
        }
        out.push_str(rest);
    }
    out
}

/// Interface text with every mark on its declaration's line: a line of marks alone
/// joined to the line after it. What a reader that compares lines reads
/// ([`crate::grade`]).
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending = String::new();
    for line in text.split_inclusive('\n') {
        let (marks, rest) = split_line(line);
        if !marks.is_empty() && rest.trim().is_empty() {
            for m in marks {
                pending.push('@');
                pending.push_str(&m);
                pending.push(' ');
            }
            continue;
        }
        if pending.is_empty() {
            out.push_str(line);
        } else {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(indent);
            out.push_str(&std::mem::take(&mut pending));
            out.push_str(line.trim_start());
        }
    }
    out
}
