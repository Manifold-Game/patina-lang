//! Laying the flat file out as text: indentation (R4), spacing within a line (R6),
//! blank lines (R7), aligned `match` arrows (R2) and end-of-line comments (R5, C3).

use crate::tree::SyntaxKind as K;

use super::flat::{Comment, Flat, GapLine, Tok};

/// One level of indentation.
const INDENT: usize = 4;

/// The fewest spaces between code and the comment ending its line (C3): the smallest
/// gap in the owner's examples (`tasks.pta:8`).
const COMMENT_GAP: usize = 2;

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

pub(crate) fn print(f: &Flat, src: &str) -> String {
    let mut lines: Vec<Line> = Vec::new();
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
    out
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
    if b.kind == K::Punct {
        match b.text.as_str() {
            // A parameter that takes any number of values: `values: ..int` [C12].
            ".." if pb == K::Param => return true,
            "," | ";" | ")" | "]" | ":" | "?" | ".." => return false,
            // A member's dot; a case's dot (`.waiting`) and a merge rule's
            // (`merge .mean`, items-1) are spaced like any value.
            "." | "?." if !matches!(pb, K::DotCase | K::Pattern | K::MergeClause) => {
                return false;
            }
            // A call's, a declaration's or a case's own brackets.
            "(" if matches!(
                pb,
                K::ArgList
                    | K::ParamList
                    | K::UpgradeMember
                    | K::SyncModifier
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

/// R2: the arms of one `match` (or `wait first`) that start their lines put their
/// `=>` in one column, one space after the longest pattern.
fn align_arrows(lines: &mut [Line]) {
    let mut widest: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for line in lines.iter() {
        if let Some((table, at)) = line.arrow {
            let w = widest.entry(table).or_default();
            *w = (*w).max(line.indent + at);
        }
    }
    for line in lines.iter_mut() {
        if let Some((table, at)) = line.arrow {
            let pad = widest[&table] - (line.indent + at);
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
