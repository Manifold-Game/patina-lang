//! Laying the flat file out as text: indentation (R4), spacing within a line (R6),
//! blank lines (R7), aligned `match` arrows (R2) and end-of-line comments (R5, C3).

use crate::tree::SyntaxKind as K;

use super::flat::{Comment, Flat, GapLine, Tok};

/// One level of indentation.
const INDENT: usize = 4;

/// The fewest spaces between code and the comment ending its line (C3): the smallest
/// gap in the owner's examples (`tasks.pta:8`).
const COMMENT_GAP: usize = 2;

/// R2's runs, after gofmt's rule for aligning a composite literal's keys (go/printer,
/// `exprList`): two arms next to each other whose patterns are both at most this wide
/// (in characters) are in one run, whatever their ratio. gofmt says 40; the owner's
/// examples align patterns up to 19 wide with `else` (the decided F2 fragment) and keep
/// `else` apart from 40 and 43 wide `where` arms (`tasks.pta`), so 20.
const RUN_SMALL: usize = 20;

/// R2's runs: an arm whose pattern is this many times as wide as the run's so far
/// (their geometric mean), or as many times as narrow, starts a new run. gofmt's.
const RUN_RATIO: f64 = 2.5;

/// The file laid out: its text, and what R1's width needs to know of it.
pub(crate) struct Printed {
    pub(crate) text: String,
    /// Each token's line, by index into [`Self::width`].
    pub(crate) line_of: Vec<usize>,
    /// Each line's width of code: its indentation and its code, in characters, without
    /// the comment that ends it.
    pub(crate) width: Vec<usize>,
}

struct Line {
    indent: usize,
    text: String,
    /// The first code token on the line; none for a comment line or a blank one.
    first: Option<usize>,
    trailing: Option<Comment>,
    /// The `match` (or `wait`) whose arm starts this line, and the column of the space
    /// before the arm's `=>` within `text`, in characters.
    arrow: Option<(usize, usize)>,
}

impl Line {
    fn other(indent: usize, text: String) -> Self {
        Line {
            indent,
            text,
            first: None,
            trailing: None,
            arrow: None,
        }
    }
}

/// A bracket being laid out: lines inside it are indented one level past the line it
/// opened on, and one more while an item inside runs over several lines.
struct Frame {
    open_indent: usize,
    content: usize,
    continued: bool,
}

pub(crate) fn print(f: &Flat, src: &str) -> Printed {
    let mut lines: Vec<Line> = Vec::new();
    let mut line_of: Vec<usize> = Vec::with_capacity(f.toks.len());
    let mut frames = vec![Frame {
        open_indent: 0,
        content: 0,
        continued: false,
    }];
    for (i, t) in f.toks.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| &f.toks[p]);
        if prev.is_none() || t.gap.breaks {
            let frame = frames.last_mut().expect("the file's frame");
            // A line starts a new item when the one before ended a statement, or ended
            // in a separator or an opening bracket; otherwise it goes on with the item.
            let fresh = prev.is_none_or(|p| {
                t.gap.ends_statement
                    || (p.kind == K::Punct
                        && matches!(p.text.as_str(), "," | ";" | "{" | "(" | "["))
            });
            frame.continued = !fresh;
            let level = frame.content + if frame.continued { INDENT } else { 0 };
            let after_open = prev.is_none_or(Tok::opens);
            gap_lines(&mut lines, &t.gap.lines, level, after_open, t.closes());
            let indent = if t.closes() { frame.open_indent } else { level };
            lines.push(Line {
                indent,
                text: String::new(),
                first: Some(i),
                trailing: None,
                arrow: None,
            });
        }
        line_of.push(lines.len() - 1);
        let line = lines.last_mut().expect("a line");
        if let Some(p) = prev
            && !line.text.is_empty()
            && spaced(f, p, t)
        {
            line.text.push(' ');
        }
        if t.is("=>")
            && matches!(f.nodes[t.node].kind, K::MatchArm | K::RaceArm)
            && line.first == Some(f.nodes[t.node].first)
            && let Some(table) = f.nodes[t.node].parent
        {
            let at = line.text.trim_end().chars().count();
            line.arrow = Some((table, at));
        }
        line.text.push_str(&t.text);
        if let Some(c) = &t.trailing {
            line.trailing = Some(c.clone());
        }
        let indent = line.indent;
        if t.opens() {
            frames.push(Frame {
                open_indent: indent,
                content: indent + INDENT,
                continued: false,
            });
        } else if t.closes() && frames.len() > 1 {
            frames.pop();
        }
    }
    let after_open = f.toks.is_empty();
    gap_lines(&mut lines, &f.tail.lines, 0, after_open, true);
    align_arrows(&mut lines);
    let width = lines
        .iter()
        .map(|l| match l.text.is_empty() {
            true => 0,
            false => l.indent + l.text.chars().count(),
        })
        .collect();
    place_comments(f, src, &mut lines);
    let newline = if f.crlf { "\r\n" } else { "\n" };
    let mut out = String::new();
    if f.bom {
        out.push('\u{feff}');
    }
    for line in &lines {
        if !line.text.is_empty() {
            out.extend(std::iter::repeat_n(' ', line.indent));
            out.push_str(&line.text);
        }
        out.push_str(newline);
    }
    Printed {
        text: out,
        line_of,
        width,
    }
}

/// The blank and comment lines before a line of code (R7): at most one blank line in a
/// row, none just inside an opening bracket or just before a closing one (or at the
/// start or end of the file).
fn gap_lines(
    lines: &mut Vec<Line>,
    gap: &[GapLine],
    indent: usize,
    after_open: bool,
    before_close: bool,
) {
    let mut out: Vec<Line> = Vec::new();
    for g in gap {
        match g {
            GapLine::Blank => {
                let first = out.is_empty();
                let after_blank = out.last().is_some_and(|l| l.text.is_empty());
                let dropped = after_blank || (first && after_open);
                if !dropped {
                    out.push(Line::other(0, String::new()));
                }
            }
            GapLine::Comment(text) => out.push(Line::other(indent, text.clone())),
        }
    }
    if before_close {
        while out.last().is_some_and(|l| l.text.is_empty()) {
            out.pop();
        }
    }
    // A blank line the gap starts with also follows a blank one already written.
    if lines
        .last()
        .is_some_and(|l| l.text.is_empty() && l.first.is_none())
        && out.first().is_some_and(|l| l.text.is_empty())
    {
        out.remove(0);
    }
    lines.append(&mut out);
}

/// R6: whether a space goes between two tokens on one line.
fn spaced(f: &Flat, a: &Tok, b: &Tok) -> bool {
    let (pa, pb) = (f.nodes[a.node].kind, f.nodes[b.node].kind);
    // Inside a mark, what it names is written as it reads: a space after a comma
    // only (`@key(belts:conveyor)`, `@reads(count, Entity.position)`).
    if pa == K::Mark && a.node == b.node {
        return a.is(",");
    }
    if b.kind == K::Punct {
        match b.text.as_str() {
            // A parameter that takes any number of values: `values: ..int` [C12].
            ".." if pb == K::Param => return true,
            "," | ";" | ")" | "]" | ":" | "?" | ".." => return false,
            // An asset's path takes a `.` with a name after it, so a member's dot
            // after an asset keeps the space it was written with:
            // `@base:key .name` touching would read as the asset `@base:key.name`.
            "." if a.kind == K::Asset => return true,
            // A member's dot; a case's dot (`.waiting`) and a merge rule's
            // (`merge .mean`, items-1) are spaced like any value.
            "." | "?." if !matches!(pb, K::DotCase | K::Pattern | K::VarClause) => {
                return false;
            }
            // A call's, a declaration's or a case's own brackets.
            "(" if matches!(
                pb,
                K::ArgList
                    | K::ParamList
                    | K::UpgradeMember
                    | K::Modifier
                    | K::Pattern
                    | K::HostItem
            ) =>
            {
                return false;
            }
            // `deprecated("why")` before an item or a member [X6].
            "(" if a.kind == K::Ident && a.text == "deprecated" => return false,
            // An index touches what it indexes (`listings[id]`).
            "[" if pb == K::ArgList => return false,
            "}" => return !a.is("{"),
            _ => {}
        }
    }
    if a.kind == K::Punct {
        match a.text.as_str() {
            "(" | "[" | "." | "?." | ".." | "~" | "!" => return false,
            // A number below zero, as a value or as a pattern (`-1 =>`).
            "-" if matches!(pa, K::PrefixExpr | K::Pattern) => return false,
            _ => {}
        }
    }
    true
}

/// R2: the arms of one `match` (or `wait first`) that start their lines, in runs
/// ([`runs`]): each run puts its `=>` in one column, one space after its longest
/// pattern. An arm much wider than the arms before it starts a new run, and so do the
/// arms after it, so short arms and `else =>` keep their arrows close (decided by the
/// owner, 2026-11-21).
fn align_arrows(lines: &mut [Line]) {
    // Each table's arms, in order, by line.
    let mut tables: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some((table, _)) = line.arrow else {
            continue;
        };
        match tables.iter_mut().find(|(t, _)| *t == table) {
            Some((_, arms)) => arms.push(i),
            None => tables.push((table, vec![i])),
        }
    }
    let at = |l: &Line| l.arrow.map_or(0, |(_, at)| at);
    for (_, arms) in tables {
        let widths: Vec<usize> = arms.iter().map(|&i| at(&lines[i])).collect();
        for run in runs(&widths) {
            let run = &arms[run];
            let widest = run
                .iter()
                .map(|&i| lines[i].indent + at(&lines[i]))
                .max()
                .unwrap_or(0);
            for &i in run {
                let line = &mut lines[i];
                let at = at(line);
                let pad = widest - (line.indent + at);
                if pad > 0 {
                    let byte = line
                        .text
                        .char_indices()
                        .nth(at)
                        .map_or(line.text.len(), |(b, _)| b);
                    line.text.insert_str(byte, &" ".repeat(pad));
                }
            }
        }
    }
}

/// R2: a table's arms split into runs by their patterns' widths, in order, as gofmt
/// splits a composite literal's keys: an arm joins the run above it when it and the arm
/// before it are both at most [`RUN_SMALL`] wide, or when its width is within
/// [`RUN_RATIO`] times the run's (the geometric mean of its arms'), either way.
/// Otherwise it starts a run of its own. Blank lines and comments between arms don't
/// split a run (C12).
pub(crate) fn runs(widths: &[usize]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    // The sum of the logarithms of the run's widths so far.
    let mut ln_sum = 0.0f64;
    for (k, &w) in widths.iter().enumerate() {
        let size = w.max(1) as f64;
        if k > start && (widths[k - 1] > RUN_SMALL || w > RUN_SMALL) {
            let mean = (ln_sum / (k - start) as f64).exp();
            let ratio = size / mean;
            if ratio >= RUN_RATIO || ratio * RUN_RATIO <= 1.0 {
                out.push(start..k);
                start = k;
                ln_sum = 0.0;
            }
        }
        ln_sum += size.ln();
    }
    if start < widths.len() {
        out.push(start..widths.len());
    }
    out
}

/// R5 and C3: each end-of-line comment keeps its column; comments on neighbouring
/// lines (no blank line between) at one column move together, to two spaces past the
/// longest code among them, once any of them would come closer than that. A comment
/// whose line the formatter split goes two spaces after its code.
fn place_comments(f: &Flat, src: &str, lines: &mut [Line]) {
    let blank: Vec<bool> = src.split('\n').map(|l| l.trim().is_empty()).collect();
    let end = |l: &Line| l.indent + l.text.chars().count();
    let kept = |l: &Line, c: &Comment| {
        l.first
            .is_some_and(|i| f.toks[i].began_line && f.toks[i].line == c.line)
    };
    // Groups of lines, by index into `lines`.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut last: Option<(usize, usize, usize)> = None; // (col, source line, group)
    for (i, line) in lines.iter().enumerate() {
        let Some(c) = &line.trailing else { continue };
        if !kept(line, c) {
            groups.push(vec![i]);
            last = None;
            continue;
        }
        let joins = last.is_some_and(|(col, at, _)| {
            col == c.col && at < c.line && !blank[at + 1..c.line].iter().any(|&b| b)
        });
        match last {
            Some((_, _, g)) if joins => groups[g].push(i),
            _ => groups.push(vec![i]),
        }
        last = Some((c.col, c.line, groups.len() - 1));
    }
    for group in groups {
        let longest = group
            .iter()
            .map(|&i| end(&lines[i]) + COMMENT_GAP)
            .max()
            .unwrap_or(0);
        let col = group
            .iter()
            .filter(|&&i| {
                lines[i]
                    .trailing
                    .as_ref()
                    .is_some_and(|c| kept(&lines[i], c))
            })
            .map(|&i| lines[i].trailing.as_ref().map_or(0, |c| c.col))
            .max()
            .unwrap_or(0)
            .max(longest);
        for i in group {
            let line = &mut lines[i];
            let Some(c) = line.trailing.take() else {
                continue;
            };
            let pad = col - (line.indent + line.text.chars().count());
            line.text.push_str(&" ".repeat(pad));
            line.text.push_str(&c.text);
        }
    }
}
