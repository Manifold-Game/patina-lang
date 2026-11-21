//! The promise that formatting never changes meaning, checked on every call: the
//! output is parsed again and its tree compared with the input's.
//!
//! Each tree is read as a stream of nodes entered and left and the code tokens between,
//! leaving out exactly what the formatter may change:
//!
//! - whitespace, and line breaks that don't end a statement (trivia);
//! - how statements are separated: a run of statement ends (line ends and `;`) counts
//!   as one, and none counts just inside `{` or just before `}`;
//! - a comma just before `)` or `]` (C6);
//! - braces around an arm of a `match` that holds one statement that could stand bare
//!   after `=>` (R3): `=> { x }` reads as `=> x`, and `=> { if c { … } }` as the bare
//!   `if` it means.
//!
//! Comments are compared on their own: the same text, in the same order, after the same
//! number of code tokens, each still on a line of its own or at the end of a line.

use crate::tree::{SyntaxElement, SyntaxKind as K, SyntaxNode};

#[derive(Clone, Copy, Debug)]
enum Ev<'a> {
    Enter(K),
    Leave(K),
    Tok(K, &'a str, u32),
    Sep(u32),
}

impl Ev<'_> {
    fn same(&self, other: &Ev<'_>) -> bool {
        match (self, other) {
            (Ev::Enter(a), Ev::Enter(b)) | (Ev::Leave(a), Ev::Leave(b)) => a == b,
            (Ev::Tok(a, x, _), Ev::Tok(b, y, _)) => a == b && x == y,
            (Ev::Sep(_), Ev::Sep(_)) => true,
            _ => false,
        }
    }

    fn at(&self) -> Option<u32> {
        match self {
            Ev::Tok(_, _, at) | Ev::Sep(at) => Some(*at),
            _ => None,
        }
    }

    fn is_tok(&self, text: &str) -> bool {
        matches!(self, Ev::Tok(K::Punct, t, _) if *t == text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Remark {
    text: String,
    /// Alone on its line, not after code.
    own_line: bool,
    /// How many code tokens of the stream come before it.
    after: usize,
}

/// How a node is read: as itself, or (an arm's braces) without its own brackets, statement
/// ends or even its own entry.
#[derive(Clone, Copy, Default)]
struct Reading {
    hidden: bool,
    drop_braces: bool,
    drop_seps: bool,
    as_kind: Option<K>,
}

struct Stream<'a> {
    evs: Vec<Ev<'a>>,
    /// Each comment, with the number of events before it.
    remarks: Vec<(String, bool, usize)>,
}

fn read(root: &SyntaxNode) -> Stream<'_> {
    let mut s = Stream {
        evs: Vec::new(),
        remarks: Vec::new(),
    };
    let mut code_on_line = false;
    let mut stack: Vec<(&SyntaxNode, usize, Reading)> = vec![(root, 0, Reading::default())];
    s.evs.push(Ev::Enter(root.kind));
    while let Some(top) = stack.last_mut() {
        let (node, at, how) = (top.0, top.1, top.2);
        let Some(child) = node.children.get(at) else {
            if !how.hidden {
                s.evs.push(Ev::Leave(how.as_kind.unwrap_or(node.kind)));
            }
            stack.pop();
            continue;
        };
        top.1 += 1;
        match child {
            SyntaxElement::Node(n) => {
                let how = reading_of(node, n, how);
                if !how.hidden {
                    s.evs.push(Ev::Enter(how.as_kind.unwrap_or(n.kind)));
                }
                stack.push((n, 0, how));
            }
            SyntaxElement::Token(t) => match t.kind {
                K::Whitespace | K::LineBreak => {
                    if t.kind == K::LineBreak {
                        code_on_line = false;
                    }
                }
                K::Comment => {
                    s.remarks
                        .push((t.text.trim_end().to_string(), !code_on_line, s.evs.len()));
                }
                K::Newline => {
                    code_on_line = false;
                    if !how.drop_seps {
                        s.evs.push(Ev::Sep(t.range.start));
                    }
                }
                _ if t.text == ";" && t.kind == K::Punct => {
                    code_on_line = true;
                    if !how.drop_seps {
                        s.evs.push(Ev::Sep(t.range.start));
                    }
                }
                _ => {
                    code_on_line = true;
                    let brace = t.kind == K::Punct && (t.text == "{" || t.text == "}");
                    if !(how.drop_braces && brace) {
                        s.evs.push(Ev::Tok(t.kind, &t.text, t.range.start));
                    }
                }
            },
        }
    }
    s
}

/// How a child node is read, given its parent and how the parent is read: an arm's
/// body that reads as the bare form (R3), and that body's one statement.
fn reading_of(parent: &SyntaxNode, child: &SyntaxNode, parent_reading: Reading) -> Reading {
    if parent.kind == K::MatchArm
        && let Some((body, block, _, _)) = bare_arm(parent)
        && std::ptr::eq(body, child)
    {
        return block;
    }
    if parent_reading.drop_braces
        && let Some((_, _, stmt, inner)) = bare_block(parent)
        && std::ptr::eq(stmt, child)
    {
        return inner;
    }
    Reading::default()
}

type Bare<'a> = (&'a SyntaxNode, Reading, &'a SyntaxNode, Reading);

/// An arm whose body is a block of one statement that could stand bare after `=>`:
/// the block, read hidden with its braces and statement ends, and the statement, read
/// as its bare form (an expression statement hidden, an `if` as the `if` value it is).
fn bare_arm(arm: &SyntaxNode) -> Option<Bare<'_>> {
    let body = arm.nodes().last()?;
    if body.kind != K::Block {
        return None;
    }
    bare_block(body)
}

fn bare_block(body: &SyntaxNode) -> Option<Bare<'_>> {
    let mut stmts = body.nodes();
    let stmt = stmts.next()?;
    if stmts.next().is_some() {
        return None;
    }
    let as_kind = match stmt.kind {
        K::ExprStmt => None,
        K::ReturnStmt | K::FailStmt | K::BreakStmt | K::ContinueStmt => Some(stmt.kind),
        K::IfStmt
            if stmt
                .nodes()
                .all(|n| !matches!(n.kind, K::ElseBranch | K::IfLet | K::IfMod)) =>
        {
            Some(K::IfExpr)
        }
        _ => return None,
    };
    let block = Reading {
        hidden: true,
        drop_braces: true,
        drop_seps: true,
        as_kind: None,
    };
    let inner = Reading {
        hidden: as_kind.is_none(),
        drop_braces: false,
        drop_seps: true,
        as_kind,
    };
    Some((body, block, stmt, inner))
}

fn stream(root: &SyntaxNode) -> (Vec<Ev<'_>>, Vec<Remark>) {
    let s = read(root);
    let n = s.evs.len();
    // Statement ends: keep the first of a run, none after `{` or the start, none
    // before `}` or the end.
    let mut keep = vec![true; n];
    let mut prev_code: Option<usize> = None;
    for (i, ev) in s.evs.iter().enumerate() {
        match ev {
            Ev::Sep(_) => {
                let after = prev_code
                    .is_none_or(|p| matches!(s.evs[p], Ev::Sep(_)) || s.evs[p].is_tok("{"));
                if after {
                    keep[i] = false;
                } else {
                    prev_code = Some(i);
                }
            }
            Ev::Tok(..) => prev_code = Some(i),
            _ => {}
        }
    }
    let mut next_code: Option<usize> = None;
    for i in (0..n).rev() {
        match s.evs[i] {
            Ev::Sep(_) if keep[i] => {
                if next_code.is_none_or(|q| s.evs[q].is_tok("}")) {
                    keep[i] = false;
                } else {
                    next_code = Some(i);
                }
            }
            Ev::Tok(..) => {
                // C6: a comma just before `)` or `]`.
                if s.evs[i].is_tok(",")
                    && next_code.is_some_and(|q| s.evs[q].is_tok(")") || s.evs[q].is_tok("]"))
                {
                    keep[i] = false;
                } else {
                    next_code = Some(i);
                }
            }
            _ => {}
        }
    }
    let mut evs = Vec::with_capacity(n);
    let mut toks_before = vec![0usize; n + 1];
    let mut toks = 0;
    for i in 0..n {
        toks_before[i] = toks;
        if keep[i] {
            if matches!(s.evs[i], Ev::Tok(..)) {
                toks += 1;
            }
            evs.push(s.evs[i]);
        }
    }
    toks_before[n] = toks;
    let remarks = s
        .remarks
        .into_iter()
        .map(|(text, own_line, at)| Remark {
            text,
            own_line,
            after: toks_before[at],
        })
        .collect();
    (evs, remarks)
}

/// Why two trees differ in meaning, at a byte of the second's text; none when they
/// don't.
pub(crate) fn differ(before: &SyntaxNode, after: &SyntaxNode) -> Option<(u32, String)> {
    let (a, ra) = stream(before);
    let (b, rb) = stream(after);
    if let Some(i) = (0..a.len().min(b.len())).find(|&i| !a[i].same(&b[i])) {
        let at = b[i..].iter().find_map(Ev::at).unwrap_or(after.range.end);
        return Some((
            at,
            format!(
                "the code would read differently ({:?} became {:?})",
                a[i], b[i]
            ),
        ));
    }
    if a.len() != b.len() {
        return Some((
            after.range.end,
            "the code would read differently (its end moved)".into(),
        ));
    }
    if ra != rb {
        let i = (0..ra.len().min(rb.len()))
            .find(|&i| ra[i] != rb[i])
            .unwrap_or(ra.len().min(rb.len()));
        let what = ra
            .get(i)
            .or(rb.get(i))
            .map_or(String::new(), |r| format!(" (`{}`)", r.text));
        return Some((
            after.range.end,
            format!("a comment would move or change{what}"),
        ));
    }
    None
}
