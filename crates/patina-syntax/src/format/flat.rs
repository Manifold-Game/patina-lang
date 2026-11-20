//! The file as the printer sees it: its code tokens in order, each with what stands
//! before it (a line break, blank lines, lines holding only a comment) and the comment
//! at the end of its line; and the tree's nodes, each as the run of code tokens it
//! covers. Whitespace is gone: the printer makes its own.
//!
//! Built by one walk over the tree, as a loop (the tree may nest
//! [`crate::MAX_TREE_DEPTH`] deep).

use crate::tree::{SyntaxElement, SyntaxKind as K, SyntaxNode};

/// A node of the tree, by its place in the walk (its parent comes before it).
pub(crate) struct Node {
    pub kind: K,
    pub parent: Option<usize>,
    /// The code tokens it covers: `first..end`.
    pub first: usize,
    pub end: usize,
    /// Its descendants are the nodes after it, up to this one.
    pub below_end: usize,
}

/// What stands between a token and the code before it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Gap {
    /// The token starts a line.
    pub breaks: bool,
    /// The first line break ends a statement (a [`K::Newline`], not a line that goes on).
    pub ends_statement: bool,
    /// The lines between the line before and the token's own: blank, or a comment alone.
    pub lines: Vec<GapLine>,
}

#[derive(Clone, Debug)]
pub(crate) enum GapLine {
    Blank,
    Comment(String),
}

/// A comment at the end of a line of code.
#[derive(Clone, Debug)]
pub(crate) struct Comment {
    pub text: String,
    /// Its column in the source, in characters from the start of its line.
    pub col: usize,
    /// Its line in the source, from 0.
    pub line: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Tok {
    pub kind: K,
    pub text: String,
    /// The node it is a child of.
    pub node: usize,
    pub gap: Gap,
    /// The comment ending this token's line, when this token is the last before it.
    pub trailing: Option<Comment>,
    /// The token started a line in the source.
    pub began_line: bool,
    /// Its line in the source, from 0 (a token the formatter adds takes its neighbour's).
    pub line: usize,
}

impl Tok {
    pub fn is(&self, punct: &str) -> bool {
        self.kind == K::Punct && self.text == punct
    }

    pub fn opens(&self) -> bool {
        self.kind == K::Punct && matches!(self.text.as_str(), "(" | "[" | "{")
    }

    pub fn closes(&self) -> bool {
        self.kind == K::Punct && matches!(self.text.as_str(), ")" | "]" | "}")
    }
}

pub(crate) struct Flat {
    pub nodes: Vec<Node>,
    pub toks: Vec<Tok>,
    /// What follows the last token: comment lines and blank lines.
    pub tail: Gap,
    /// The file starts with a byte-order mark.
    pub bom: bool,
    /// The file's first line ends with `\r\n`.
    pub crlf: bool,
}

pub(crate) fn flatten(root: &SyntaxNode) -> Flat {
    let mut f = Flat {
        nodes: vec![Node {
            kind: root.kind,
            parent: None,
            first: 0,
            end: 0,
            below_end: 1,
        }],
        toks: Vec::new(),
        tail: Gap::default(),
        bom: false,
        crlf: false,
    };
    let (mut line, mut col) = (0usize, 0usize);
    // Before the first token is the start of a line.
    let mut gap = Gap {
        breaks: true,
        ..Gap::default()
    };
    // Nothing yet on the line being read.
    let mut line_empty = true;
    let mut ending_known = false;
    let mut stack: Vec<(&SyntaxNode, usize, usize)> = vec![(root, 0, 0)];
    while let Some(top) = stack.last_mut() {
        let (node, at, id) = (top.0, top.1, top.2);
        let Some(child) = node.children.get(at) else {
            f.nodes[id].end = f.toks.len();
            f.nodes[id].below_end = f.nodes.len();
            stack.pop();
            continue;
        };
        top.1 += 1;
        let t = match child {
            // Text with `{…}` in it is printed as written, as text with none is: the
            // formatter never changes what a literal holds [FL C33].
            SyntaxElement::Node(n) if n.kind == K::Text => {
                let text = n.text();
                let began_line = gap.breaks;
                f.toks.push(Tok {
                    kind: K::Str,
                    text: text.clone(),
                    node: id,
                    gap: std::mem::take(&mut gap),
                    trailing: None,
                    began_line,
                    line,
                });
                col += text.chars().count();
                line_empty = false;
                continue;
            }
            SyntaxElement::Node(n) => {
                let first = f.toks.len();
                f.nodes.push(Node {
                    kind: n.kind,
                    parent: Some(id),
                    first,
                    end: first,
                    below_end: 0,
                });
                stack.push((n, 0, f.nodes.len() - 1));
                continue;
            }
            SyntaxElement::Token(t) => t,
        };
        match t.kind {
            K::Whitespace => {
                // A byte-order mark is no column (as `LineIndex` counts).
                let text = t.text.trim_start_matches('\u{feff}');
                if text.len() != t.text.len() && t.range.start == 0 {
                    f.bom = true;
                }
                col += text.chars().count();
            }
            K::Comment => {
                let text = t.text.trim_end().to_string();
                let width = t.text.chars().count();
                match f.toks.last_mut() {
                    Some(last) if !gap.breaks => {
                        last.trailing = Some(Comment { text, col, line });
                    }
                    _ => gap.lines.push(GapLine::Comment(text)),
                }
                col += width;
                line_empty = false;
            }
            K::Newline | K::LineBreak => {
                if !ending_known {
                    f.crlf = t.text == "\r\n";
                    ending_known = true;
                }
                if gap.breaks {
                    if line_empty {
                        gap.lines.push(GapLine::Blank);
                    }
                } else {
                    gap.breaks = true;
                    gap.ends_statement = t.kind == K::Newline;
                }
                line += 1;
                col = 0;
                line_empty = true;
            }
            _ => {
                let began_line = gap.breaks;
                f.toks.push(Tok {
                    kind: t.kind,
                    text: t.text.clone(),
                    node: id,
                    gap: std::mem::take(&mut gap),
                    trailing: None,
                    began_line,
                    line,
                });
                col += t.text.chars().count();
                line_empty = false;
            }
        }
    }
    f.tail = gap;
    f
}
