//! The rules that change more than spacing: they add line breaks, commas and braces.
//! Each works on the flat file ([`Flat`]); the printer then lays it out.
//!
//! - R3, braces on every arm of a `match` once one arm needs them (decisions.md, O1);
//! - R1, a call with three or more labelled arguments kept in its author's form, on one
//!   line or one argument per line, and one per line once it runs past [`WIDTH`]
//!   (decided by the owner, 2026-11-21), and C6, a trailing comma exactly when a list's
//!   closing bracket starts its own line;
//! - C7, a `{ … }` whose inside spans lines puts its inside on lines of its own.

use std::collections::BTreeMap;

use crate::tree::SyntaxKind as K;

use super::flat::{Flat, Gap, Tok};

/// R1's line width, in characters of code (an end-of-line comment is not counted): a
/// call with three or more labelled arguments written on one line stays there up to
/// it, and goes one argument per line past it. The owner's one-line calls of that
/// kind reach 92 (`grapple.pta:17`). No other line is wrapped at any width.
pub(crate) const WIDTH: usize = 100;

pub(crate) fn apply(f: &mut Flat) {
    arm_braces(f);
    lists(f, &[]);
    expand_braces(f);
}

/// R1 past the width: the calls `ids` (from [`too_wide`]) go one argument per line,
/// with what that brings (C6's trailing comma, C7's opened braces).
pub(crate) fn break_calls(f: &mut Flat, ids: &[usize]) {
    lists(f, ids);
    expand_braces(f);
}

/// R1's calls laid out on one line whose line runs past [`WIDTH`]: on each such line,
/// the outermost and leftmost of them (a node's index is its place in the tree's
/// order). Breaking it may bring the rest within the width, so the formatter breaks
/// these, lays the file out again and asks again. `line_of` is each token's line and
/// `width` each line's width of code, as laid out.
pub(crate) fn too_wide(f: &Flat, line_of: &[usize], width: &[usize]) -> Vec<usize> {
    let labels = labels(f);
    let mut first_on: BTreeMap<usize, usize> = BTreeMap::new();
    for id in 0..f.nodes.len() {
        let Some((open, starts)) = r1_call(f, &labels, id) else {
            continue;
        };
        if starts.iter().any(|&i| f.toks[i].gap.breaks) {
            continue;
        }
        let line = line_of[open];
        if width[line] > WIDTH {
            first_on.entry(line).or_insert(id);
        }
    }
    first_on.into_values().collect()
}

/// Written labels per argument list (C1: a struct literal's shorthand is no label).
fn labels(f: &Flat) -> Vec<usize> {
    let mut labels = vec![0usize; f.nodes.len()];
    for node in &f.nodes {
        if node.kind != K::Label {
            continue;
        }
        if let Some(arg) = node.parent
            && f.nodes[arg].kind == K::Arg
            && let Some(list) = f.nodes[arg].parent
            && f.nodes[list].kind == K::ArgList
        {
            labels[list] += 1;
        }
    }
    labels
}

/// Node `id` as one of R1's calls (a call's `( )` with three or more written labels):
/// its `(`, and the tokens that start a line when it is laid out one per line (each
/// argument's first, and the `)`).
fn r1_call(f: &Flat, labels: &[usize], id: usize) -> Option<(usize, Vec<usize>)> {
    let node = &f.nodes[id];
    if node.kind != K::ArgList || labels[id] < 3 || node.end < node.first + 2 {
        return None;
    }
    let (open, close) = (node.first, node.end - 1);
    if !f.toks[open].is("(") || !f.toks[close].closes() {
        return None;
    }
    let own_comma = |i: usize| f.toks[i].node == id && f.toks[i].is(",");
    let starts = std::iter::once(open + 1)
        .chain((open + 1..close).filter(|&i| own_comma(i)).map(|i| i + 1))
        .filter(|&i| i < close)
        .chain(std::iter::once(close))
        .collect();
    Some((open, starts))
}

/// A token the formatter adds, beside `near` (whose line it takes).
fn added(text: &str, node: usize, near: &Tok) -> Tok {
    Tok {
        kind: K::Punct,
        text: text.to_string(),
        node,
        gap: Gap::default(),
        trailing: None,
        began_line: false,
        line: near.line,
    }
}

/// Rebuild the tokens with `inserts` (each before the token at that index, or at the
/// end) and without the tokens at `deletes`. A node keeps covering its own tokens: a
/// token added before a node's first token or after its last is outside it. A token
/// added on the line of the one before takes that one's end-of-line comment, which
/// must stay last on the line. A deleted token's comment goes to the token before it,
/// and its line breaks to the token after it.
fn rebuild(f: &mut Flat, mut inserts: Vec<(usize, Tok)>, deletes: &[usize]) {
    if inserts.is_empty() && deletes.is_empty() {
        return;
    }
    inserts.sort_by_key(|(at, _)| *at);
    let old = std::mem::take(&mut f.toks);
    let n = old.len();
    // Where each old token went (or the next kept one would), and where the tokens
    // before it end.
    let mut starts = vec![0usize; n + 1];
    let mut ends = vec![0usize; n + 1];
    let mut out: Vec<Tok> = Vec::with_capacity(n + inserts.len());
    let mut ins = inserts.into_iter().peekable();
    let mut deleted = vec![false; n];
    for &d in deletes {
        deleted[d] = true;
    }
    let mut carry: Option<Gap> = None;
    let push_added = |out: &mut Vec<Tok>, mut t: Tok| {
        if !t.gap.breaks
            && let Some(prev) = out.last_mut()
        {
            t.trailing = prev.trailing.take();
        }
        out.push(t);
    };
    for (i, mut tok) in old.into_iter().enumerate() {
        ends[i] = out.len();
        while let Some((_, t)) = ins.next_if(|(at, _)| *at == i) {
            push_added(&mut out, t);
        }
        starts[i] = out.len();
        if deleted[i] {
            if let Some(c) = tok.trailing.take()
                && let Some(prev) = out.last_mut()
            {
                prev.trailing = Some(c);
            }
            if tok.gap.breaks {
                carry = Some(tok.gap);
            }
            continue;
        }
        if let Some(gap) = carry.take() {
            let mut lines = gap.lines;
            lines.append(&mut tok.gap.lines);
            tok.gap = Gap {
                breaks: true,
                ends_statement: gap.ends_statement || tok.gap.ends_statement,
                lines,
            };
        }
        out.push(tok);
    }
    ends[n] = out.len();
    for (_, t) in ins {
        push_added(&mut out, t);
    }
    starts[n] = out.len();
    for node in &mut f.nodes {
        let first = starts[node.first];
        node.end = ends[node.end].max(first);
        node.first = first;
    }
    f.toks = out;
}

/// A node's child nodes, in order.
pub(crate) fn children(f: &Flat, node: usize) -> impl Iterator<Item = usize> + '_ {
    (node + 1..f.nodes[node].below_end).filter(move |&m| f.nodes[m].parent == Some(node))
}

/// Whether an `if` statement can stand bare after `=>`: no `else`, no `if let`. An arm
/// `=> if c { … }` with no `else` is a statement already (the checker's `arm_if`).
fn bare_if(f: &Flat, stmt: usize) -> bool {
    !children(f, stmt).any(|m| matches!(f.nodes[m].kind, K::ElseBranch | K::IfLet | K::IfMod))
}

/// R3: once an arm of a `match` needs braces, every arm gets them [O1]. An arm needs
/// them when its block holds more than one statement, or one that could not stand
/// bare after `=>` (C4). `{}` is the decided "nothing" (`else => {}`), not a need. An
/// arm that is an `if` with an `else` is left bare: braced, it would be a statement
/// and stop giving the arm's value (C5).
fn arm_braces(f: &mut Flat) {
    let mut inserts = Vec::new();
    for m in 0..f.nodes.len() {
        if f.nodes[m].kind != K::MatchExpr {
            continue;
        }
        let arms: Vec<usize> = children(f, m)
            .filter(|&a| f.nodes[a].kind == K::MatchArm)
            .collect();
        let bodies: Vec<Option<usize>> = arms.iter().map(|&a| arm_body(f, a)).collect();
        let needs = bodies.iter().flatten().any(|&b| {
            if f.nodes[b].kind != K::Block {
                return false;
            }
            let stmts: Vec<usize> = children(f, b).collect();
            match stmts.as_slice() {
                [] => false,
                [s] => match f.nodes[*s].kind {
                    K::ExprStmt | K::ReturnStmt | K::FailStmt | K::BreakStmt | K::ContinueStmt => {
                        false
                    }
                    K::IfStmt => !bare_if(f, *s),
                    _ => true,
                },
                _ => true,
            }
        });
        if !needs {
            continue;
        }
        for (&arm, body) in arms.iter().zip(&bodies) {
            let Some(b) = *body else { continue };
            let node = &f.nodes[b];
            let wrap = match node.kind {
                K::Block => false,
                K::IfExpr => !children(f, b).any(|c| f.nodes[c].kind == K::ElseBranch),
                _ => true,
            };
            if !wrap || node.first >= node.end {
                continue;
            }
            let open = added("{", arm, &f.toks[node.first]);
            let close = added("}", arm, &f.toks[node.end - 1]);
            inserts.push((node.first, open));
            inserts.push((node.end, close));
        }
    }
    rebuild(f, inserts, &[]);
}

/// What an arm gives: the node after its `=>`.
fn arm_body(f: &Flat, arm: usize) -> Option<usize> {
    let arrow = (f.nodes[arm].first..f.nodes[arm].end)
        .find(|&i| f.toks[i].node == arm && f.toks[i].is("=>"))?;
    children(f, arm).find(|&c| f.nodes[c].first > arrow)
}

/// R1 and C6, over every list in brackets: call arguments, parameters, `[…]` lists and
/// maps. The calls `widen` go one argument per line whatever their form (R1 past the
/// width).
fn lists(f: &mut Flat, widen: &[usize]) {
    let labels = labels(f);
    let mut inserts = Vec::new();
    let mut deletes = Vec::new();
    for (id, node) in f.nodes.iter().enumerate() {
        if !matches!(
            node.kind,
            K::ArgList | K::ParamList | K::ListExpr | K::MapExpr
        ) || node.end < node.first + 2
        {
            continue;
        }
        let (open, close) = (node.first, node.end - 1);
        if !f.toks[open].opens() || !f.toks[close].closes() {
            continue;
        }
        let own = |t: &Tok, text: &str| t.node == id && t.is(text);
        let has_items = (open + 1..close).any(|i| !own(&f.toks[i], ",") && !own(&f.toks[i], ":"));
        if !has_items {
            continue;
        }
        // R1: a call with three or more labelled arguments keeps its author's form. It
        // is one argument per line once any argument or the `)` starts a line (a line
        // break after the `(` included): then every one does. Otherwise it is on one
        // line, and stays there until it runs past the width (`widen`).
        if let Some((_, starts)) = r1_call(f, &labels, id)
            && (widen.contains(&id) || starts.iter().any(|&i| f.toks[i].gap.breaks))
        {
            for i in starts {
                f.toks[i].gap.breaks = true;
            }
        }
        // C6: a trailing comma exactly when the closing bracket starts its own line.
        let last = close - 1;
        let has_comma = own(&f.toks[last], ",");
        if f.toks[close].gap.breaks && !has_comma {
            inserts.push((close, added(",", id, &f.toks[last])));
        } else if !f.toks[close].gap.breaks && has_comma {
            deletes.push(last);
        }
    }
    rebuild(f, inserts, &deletes);
}

/// C7: a `{ … }` whose inside spans lines has its inside on lines of its own: a line
/// break after the `{` and before the `}`. Inner pairs first, so an outer pair sees
/// the breaks an inner one gained.
fn expand_braces(f: &mut Flat) {
    let mut open: Vec<usize> = Vec::new();
    for c in 0..f.toks.len() {
        if f.toks[c].is("{") {
            open.push(c);
            continue;
        }
        if !f.toks[c].is("}") {
            continue;
        }
        let Some(o) = open.pop() else { continue };
        let spans = (o + 1..=c).any(|i| f.toks[i].gap.breaks)
            || (o..c).any(|i| f.toks[i].trailing.is_some());
        if !spans {
            continue;
        }
        if o + 1 < c {
            f.toks[o + 1].gap.breaks = true;
        }
        f.toks[c].gap.breaks = true;
    }
}
