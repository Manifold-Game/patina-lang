//! Semantic tokens (`textDocument/semanticTokens/full` and `/range`): the words an
//! editor colours by what they mean, beside what its grammar colours by how they
//! look.
//!
//! - **Labels** (`to:` in `door.turn(axis, to: 90deg)`, a struct's fields where it is
//!   built, a case's values in a pattern, `at_most:`): `label`, which the editor dims
//!   [R1; decisions, "Labels are dimmed"].
//! - **Enum values**: a `.case`, a case named in full (`Phase.waiting`, an imported
//!   or a dependency's enum's too), and a case where its enum declares it (with the
//!   `declaration` modifier), old names in its `was` included: `enumMember`, which
//!   has its own colour [M5].
//!
//! - **The host's words** (`component`, `client`, `sync`, `server { … }`, `on request`,
//!   `chance:`, `merge`): `keyword`. The parser knows them by where they stand; with
//!   a check of the mod, only the words the host's surface profile declares are
//!   coloured, so a word it doesn't know reads as the mistake it is.
//!
//! - **Marked values** (a unique value where it is handed over and after, a value
//!   from outside the server's trust not yet compared with anything): `variable`,
//!   with the `spent` or `unchecked` modifier, which an editor greys or tints by
//!   ([`patina_db::Analysis::value_marks`]: the core's unique-value pass, and the
//!   host's rules through its dialect). Only with a check of this very text.
//!
//! Labels, `.case`s and the host's words are read from the tree alone, so they are
//! coloured in a file that doesn't check. A case named in full needs to know which names are enums: the
//! file's own, and with a check of the mod the prelude's and its dependencies', and
//! the typed bodies' cases.

use patina_db::Analysis;
use patina_sema::dialect::ValueMark;
use patina_sema::thir::{ExprKind as TK, Node};
use patina_syntax::ast::{self, ExprKind as AK};
use patina_syntax::{SyntaxKind as K, TextRange};
use serde_json::{Value, json};

use crate::text::{Encoding, Lines};

/// The token types, by index: the legend `initialize` gives.
pub const TYPES: [&str; 4] = ["label", "enumMember", "keyword", "variable"];
/// The token modifiers, by bit.
pub const MODIFIERS: [&str; 3] = ["declaration", "spent", "unchecked"];

const LABEL: u32 = 0;
const ENUM_MEMBER: u32 = 1;
const KEYWORD: u32 = 2;
const VARIABLE: u32 = 3;
const DECLARATION: u32 = 1;
const SPENT: u32 = 1 << 1;
const UNCHECKED: u32 = 1 << 2;

/// The legend, as `initialize`'s `semanticTokensProvider` says it.
pub fn legend() -> Value {
    json!({ "tokenTypes": TYPES, "tokenModifiers": MODIFIERS })
}

/// One coloured word: where it is, its type (an index of [`TYPES`]) and its
/// modifiers (bits of [`MODIFIERS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: TextRange,
    pub ty: u32,
    pub modifiers: u32,
}

/// Every token of `text`, in order. `checked` is a check of the mod and the file's
/// path in it, when there is one: its typed bodies are read only when it checked
/// this very text.
pub fn tokens(text: &str, checked: Option<(&Analysis, &str)>) -> Vec<Token> {
    let parse = patina_syntax::parse_file(text);
    let tree = &parse.tree;
    let mut enums: Vec<String> = tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::EnumItem)
        .filter_map(|n| n.node(K::Name).and_then(|m| m.tokens().next()))
        .map(|t| t.text.clone())
        .collect();
    if let Some((a, _)) = checked {
        enums.extend(a.prelude.enums.iter().map(|e| e.name.clone()));
    }
    let mut out: Vec<Token> = Vec::new();
    let mut add = |range: TextRange, ty: u32, modifiers: u32| {
        if !range.is_empty() {
            out.push(Token {
                range,
                ty,
                modifiers,
            });
        }
    };
    let surface = checked.map(|(a, _)| &a.prelude.surface);
    for n in tree.descendants() {
        if let Some(word) = host_word(n, surface) {
            add(word.range, KEYWORD, 0);
        }
        match n.kind {
            K::Label => {
                if let Some(t) = n.token_kind(K::Ident) {
                    add(t.range, LABEL, 0);
                }
            }
            K::DotCase => {
                if let Some(t) = n.node(K::NameRef).and_then(|m| m.tokens().next()) {
                    add(t.range, ENUM_MEMBER, 0);
                }
            }
            // A case in a `match` arm's pattern (`.go(speed: .slow, steps: s) =>`):
            // a `.` and the case's name.
            K::Pattern if n.tokens().next().is_some_and(|t| t.text == ".") => {
                if let Some(t) = n.node(K::Name).and_then(|m| m.tokens().next()) {
                    add(t.range, ENUM_MEMBER, 0);
                }
            }
            K::EnumCase => {
                if let Some(t) = n.node(K::Name).and_then(|m| m.tokens().next()) {
                    add(t.range, ENUM_MEMBER, DECLARATION);
                }
                if let Some(was) = n.node(K::WasClause) {
                    for old in was.nodes().filter(|m| m.kind == K::Name) {
                        if let Some(t) = old.tokens().next() {
                            add(t.range, ENUM_MEMBER, 0);
                        }
                    }
                }
            }
            K::FieldExpr => {
                if let Some(e) = ast::Expr::cast(n)
                    && let AK::Field {
                        base: Some(base),
                        name: Some(case),
                    } = e.kind()
                    && let AK::Name(en) = base.kind()
                    && enums.contains(&en.text)
                {
                    add(case.range, ENUM_MEMBER, 0);
                }
            }
            _ => {}
        }
    }
    // A case the check found where the tree alone can't tell (an enum a dependency
    // names, or one imported under a name of its own): the last word of it.
    if let Some((a, rel)) = checked
        && a.text(rel) == Some(text)
    {
        let words: Vec<TextRange> = tree
            .descendant_tokens()
            .into_iter()
            .filter(|t| t.kind == K::Ident)
            .map(|t| t.range)
            .collect();
        for (_, _, body, file) in &a.bodies {
            if file != rel {
                continue;
            }
            patina_sema::thir::walk(&body.stmts, &mut |node| {
                if let Node::Expr(e) = node
                    && matches!(e.kind, TK::EnumCase(..))
                    && !e.range.is_empty()
                    && let Some(last) = words
                        .iter()
                        .rev()
                        .find(|w| e.range.start <= w.start && w.end <= e.range.end)
                {
                    add(*last, ENUM_MEMBER, 0);
                }
                true
            });
        }
        // A value the check marks: one token for each place, with every mark it has.
        let mut marked: Vec<Token> = Vec::new();
        for m in a.value_marks(rel) {
            let bit = match m.mark {
                ValueMark::Spent => SPENT,
                ValueMark::Unchecked => UNCHECKED,
            };
            match marked.iter_mut().find(|t| t.range == m.range) {
                Some(t) => t.modifiers |= bit,
                None => marked.push(Token {
                    range: m.range,
                    ty: VARIABLE,
                    modifiers: bit,
                }),
            }
        }
        out.extend(marked.into_iter().filter(|t| !t.range.is_empty()));
    }
    out.sort_by_key(|t| (t.range.start, t.range.end));
    out.dedup_by_key(|t| t.range.start);
    out
}

/// The host's word that node `n` is written with, if it is one: a declaration's word
/// (`component`), a modifier's (`sync`), a context block's (`server`), a trigger
/// family's (`request`), a trigger option's (`chance`) or a var clause's (`merge`).
/// With the host's surface profile, only a word it declares there.
fn host_word<'a>(
    n: &'a patina_syntax::SyntaxNode,
    surface: Option<&patina_sema::surface::SurfaceProfile>,
) -> Option<&'a patina_syntax::SyntaxToken> {
    let (word, known): (_, fn(&patina_sema::surface::SurfaceProfile, &str) -> bool) = match n.kind {
        K::KindItem => (ast::KindItem::cast(n)?.word(), |p, w| {
            p.kinds.contains_key(w)
        }),
        K::Modifier => (ast::Modifier::cast(n)?.word(), |p, w| {
            p.modifiers.contains_key(w)
        }),
        K::ContextBlock => (ast::ContextBlock::cast(n)?.keyword(), |p, w| {
            p.contexts.contains_key(w)
        }),
        K::TriggerFamily => (ast::TriggerFamily::cast(n)?.word(), |p, w| {
            p.trigger_families.contains_key(w)
        }),
        K::TriggerOption => (ast::TriggerOption::cast(n)?.word(), |p, w| {
            p.trigger_options.contains_key(w)
        }),
        K::VarClause => (ast::VarClause::cast(n)?.word(), |p, w| {
            p.var_clauses.contains_key(w)
        }),
        _ => return None,
    };
    let word = word?;
    surface.is_none_or(|p| known(p, &word.text)).then_some(word)
}

/// `tokens` as the protocol sends them: five numbers each, the line and start
/// relative to the token before, its length, type and modifiers. Only those that
/// start inside `within`, when it is given (`semanticTokens/range`).
pub fn encode(text: &str, tokens: &[Token], within: Option<TextRange>, enc: Encoding) -> Value {
    let lines = Lines::new(text);
    let mut data: Vec<u32> = Vec::with_capacity(tokens.len() * 5);
    let (mut line, mut start) = (0u32, 0u32);
    for t in tokens {
        if within.is_some_and(|w| t.range.start < w.start || t.range.start >= w.end) {
            continue;
        }
        let (l, c) = lines.position(t.range.start, enc);
        let (el, ec) = lines.position(t.range.end, enc);
        // A word is on one line; anything else is not sent.
        if el != l {
            continue;
        }
        let delta_start = if l == line { c - start } else { c };
        data.extend([l - line, delta_start, ec - c, t.ty, t.modifiers]);
        line = l;
        start = c;
    }
    json!({ "data": data })
}
