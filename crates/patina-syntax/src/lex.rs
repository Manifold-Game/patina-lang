//! The lossless lexer: every byte becomes part of a token, trivia included.
//!
//! Newlines end statements (grammar, "Lexical structure"). The lexer keeps every line
//! break and classes each one: [`SyntaxKind::Newline`] where it ends a statement,
//! [`SyntaxKind::LineBreak`] (trivia) where the line obviously continues: inside `(` or
//! `[`, after an operator or comma, before a line starting with `&&`, `||` or `??`, and
//! before a line starting with `.` or `?.` (a method chain) unless that line has a
//! top-level `=>` (a match arm). These are the draft lexer's rules, applied without dropping anything.
//!
//! "After an operator" means punctuation here. A word such as `div` is an operator only
//! where the grammar reads it as one, and a name everywhere else (`let step = 2`), which
//! the lexer cannot tell apart: the parser re-classes the break after a word it has
//! taken as an operator (`grammar.rs`, `continue_line`).

use crate::strings::{OnlyTheEnd, scan};
use crate::text::TextRange;
use crate::tree::{SyntaxKind, SyntaxToken};

const PUNCT: &[&str] = &[
    "=>", "->", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "..", "+=", "-=", "*=", "/=", "=",
    "<", ">", "+", "-", "*", "/", "%", "!", "?", ".", ",", ":", ";", "(", ")", "[", "]", "{", "}",
    "~", "|", "&", "#", "$", "^",
];

/// Units glued to numbers, longest first so `min` wins over `m` [D10, A8].
const UNITS: &[&str] = &[
    "turn", "min", "deg", "rad", "ms", "cm", "s", "t", "m", "h", "d",
];

/// Punctuation after which a line break does not end the statement.
const CONTINUES: &[&str] = &[
    "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "&&", "||", "??", "..", "=", "+=",
    "-=", "*=", "/=", "=>", "->", ",", ".", "?.",
];

/// Tokens that, starting a line, continue the previous one.
const LEADS: &[&str] = &["&&", "||", "??"];

/// Tokens that, starting a line, chain onto the previous one: `x` then `.name` or
/// `?.name` on the next line. Not when the line is a match arm (`.case => …`), and not
/// straight after a `{`, where `.case` is a value of its own.
const CHAINS: &[&str] = &[".", "?."];

/// U+FEFF: what some Windows tools put at the start of a UTF-8 file.
pub(crate) const BOM: char = '\u{feff}';

fn is_word_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Tokens covering all of `src`, in order.
pub fn lex(src: &str) -> Vec<SyntaxToken> {
    lex_at(src, 0)
}

/// [`lex`] for a piece of a file that starts at byte `base` of it (the inside of a
/// `{…}` in text): the tokens' ranges are the file's.
pub(crate) fn lex_at(src: &str, base: u32) -> Vec<SyntaxToken> {
    let mut toks = raw(src, base);
    classify_newlines(&mut toks);
    toks
}

fn raw(src: &str, base: u32) -> Vec<SyntaxToken> {
    let chars: Vec<(usize, char)> = src.char_indices().collect();
    let n = chars.len();
    let at = |i: usize| -> u32 {
        if i < n {
            chars[i].0 as u32
        } else {
            src.len() as u32
        }
    };
    let ch = |i: usize| chars.get(i).map(|&(_, c)| c);
    let mut out = Vec::new();
    let mut i = 0;
    let push = |kind: SyntaxKind, from: usize, to: usize, out: &mut Vec<SyntaxToken>| {
        let (s, e) = (at(from), at(to));
        out.push(SyntaxToken {
            kind,
            range: TextRange::new(base + s, base + e),
            text: src[s as usize..e as usize].to_string(),
        });
    };
    // A byte-order mark opening the file is not code: it is kept, as trivia, so the
    // tree still prints back the file byte for byte.
    if base == 0 && ch(0) == Some(BOM) {
        i = 1;
        push(SyntaxKind::Whitespace, 0, 1, &mut out);
    }
    while i < n {
        let c = chars[i].1;
        let start = i;
        if c == '\n' {
            i += 1;
            push(SyntaxKind::Newline, start, i, &mut out);
            continue;
        }
        if c == '\r' && ch(i + 1) == Some('\n') {
            i += 2;
            push(SyntaxKind::Newline, start, i, &mut out);
            continue;
        }
        if c.is_whitespace() {
            while i < n && chars[i].1.is_whitespace() && chars[i].1 != '\n' {
                if chars[i].1 == '\r' && ch(i + 1) == Some('\n') {
                    break;
                }
                i += 1;
            }
            push(SyntaxKind::Whitespace, start, i, &mut out);
            continue;
        }
        if c == '/' && ch(i + 1) == Some('/') {
            while i < n && chars[i].1 != '\n' && !(chars[i].1 == '\r' && ch(i + 1) == Some('\n')) {
                i += 1;
            }
            push(SyntaxKind::Comment, start, i, &mut out);
            continue;
        }
        if c == '"' {
            // Where the literal ends is `strings.rs`'s to say, for the lexer as for
            // everything else that reads one.
            let from = chars[i].0;
            let end = scan(&src[from..], &mut OnlyTheEnd);
            let to = from + end.len;
            i += chars[i..].partition_point(|&(byte, _)| byte < to);
            let kind = match end.unclosed {
                None => SyntaxKind::Str,
                Some(_) => SyntaxKind::ErrorToken,
            };
            push(kind, start, i, &mut out);
            continue;
        }
        if c == '@' {
            let mut j = i + 1;
            while j < n && (is_word(chars[j].1) || chars[j].1 == '-') {
                j += 1;
            }
            if j > i + 1 && ch(j) == Some(':') && ch(j + 1).is_some_and(is_word) {
                j += 1;
                while j < n {
                    let cj = chars[j].1;
                    let next_is_word = ch(j + 1).is_some_and(is_word);
                    // A `/` or `.` is part of the path only with a name after it:
                    // `@base:brass_key// the key` ends at the key.
                    if is_word(cj) || cj == '-' || ((cj == '/' || cj == '.') && next_is_word) {
                        j += 1;
                    } else {
                        break;
                    }
                }
                i = j;
                push(SyntaxKind::Asset, start, i, &mut out);
            } else {
                i += 1;
                push(SyntaxKind::ErrorToken, start, i, &mut out);
            }
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < n && (chars[j].1.is_ascii_digit() || chars[j].1 == '_') {
                j += 1;
            }
            let mut kind = SyntaxKind::Int;
            if j - i == 2
                && ch(j) == Some(':')
                && ch(j + 1).is_some_and(|c| c.is_ascii_digit())
                && ch(j + 2).is_some_and(|c| c.is_ascii_digit())
                && !ch(j + 3).is_some_and(|c| c.is_ascii_digit())
            {
                i = j + 3;
                push(SyntaxKind::Clock, start, i, &mut out);
                continue;
            }
            if ch(j) == Some('.') && ch(j + 1).is_some_and(|c| c.is_ascii_digit()) {
                kind = SyntaxKind::Float;
                j += 1;
                while j < n && (chars[j].1.is_ascii_digit() || chars[j].1 == '_') {
                    j += 1;
                }
            }
            if ch(j).is_some_and(is_word_start) {
                if let Some(len) = unit_at(&chars, j) {
                    j += len;
                    kind = SyntaxKind::Quantity;
                    if ch(j) == Some('/')
                        && let Some(len2) = unit_at(&chars, j + 1)
                    {
                        j += 1 + len2;
                    }
                } else {
                    // `5x`: a number glued to a word that is no unit. One error token,
                    // so the parser reports it once.
                    while j < n && is_word(chars[j].1) {
                        j += 1;
                    }
                    kind = SyntaxKind::ErrorToken;
                }
            }
            // `2/s`, `30/min`: a rate, so many a time [T5; dec:185-190]. Only a number
            // with no unit of its own, glued to `/` and a time unit: `2 / s` divides by
            // something called `s`, and `2/min(a, b)` divides by a call.
            if matches!(kind, SyntaxKind::Int | SyntaxKind::Float)
                && ch(j) == Some('/')
                && let Some(len) = unit_at(&chars, j + 1)
                && let unit = &src[at(j + 1) as usize..at(j + 1 + len) as usize]
                && matches!(unit, "ms" | "s" | "min" | "h" | "d" | "t")
                && (unit == "s" || ch(j + 1 + len) != Some('('))
            {
                j += 1 + len;
                kind = SyntaxKind::Quantity;
            }
            i = j;
            push(kind, start, i, &mut out);
            continue;
        }
        if is_word_start(c) {
            while i < n && is_word(chars[i].1) {
                i += 1;
            }
            push(SyntaxKind::Ident, start, i, &mut out);
            continue;
        }
        let rest: String = chars[i..n.min(i + 2)].iter().map(|&(_, c)| c).collect();
        if let Some(p) = PUNCT.iter().find(|p| rest.starts_with(**p)) {
            i += p.chars().count();
            push(SyntaxKind::Punct, start, i, &mut out);
            continue;
        }
        i += 1;
        push(SyntaxKind::ErrorToken, start, i, &mut out);
    }
    out
}

fn unit_at(chars: &[(usize, char)], j: usize) -> Option<usize> {
    for u in UNITS {
        let len = u.len();
        if j + len <= chars.len()
            && chars[j..j + len].iter().map(|&(_, c)| c).eq(u.chars())
            && !chars.get(j + len).is_some_and(|&(_, c)| is_word(c))
        {
            return Some(len);
        }
    }
    None
}

/// Class each line break: a statement end, or trivia where the line continues.
///
/// One pass. What a break needs from behind it is carried along (the last token that
/// is code, the open brackets, whether a statement end already stands since that
/// token); what it needs from ahead (the next token that is code, and whether that
/// token's line is a match arm) is found once for a whole run of breaks, not once per
/// break. Scanning back and ahead for every break made a run of blank or comment
/// lines cost the square of its length.
fn classify_newlines(toks: &mut [SyntaxToken]) {
    let significant = |t: &SyntaxToken| {
        !matches!(
            t.kind,
            SyntaxKind::Whitespace
                | SyntaxKind::Comment
                | SyntaxKind::Newline
                | SyntaxKind::LineBreak
        )
    };
    let mut depth: Vec<char> = Vec::new();
    let mut prev: Option<usize> = None;
    // A statement end already stands between the last code and here (or there is no
    // code yet): another line break ends nothing new.
    let mut ended = true;
    // The next token that is code, for every break before `known_until`.
    let mut next: Option<usize> = None;
    let mut known_until = 0;
    // Whether the line of the token at the index is a match arm.
    let mut arm: Option<(usize, bool)> = None;
    for i in 0..toks.len() {
        let t = &toks[i];
        if t.kind == SyntaxKind::Punct {
            // Brackets close by kind. A closer with nothing of its kind to close is a
            // stray and leaves the stack alone: popping whatever was on top let a
            // stray `)` in a block inside a call take the block's `{` off, and every
            // later line break of the block was then "inside the call's brackets".
            match t.text.as_str() {
                "(" => depth.push('('),
                "[" => depth.push('['),
                "{" => depth.push('{'),
                ")" if depth.last() == Some(&'(') => {
                    depth.pop();
                }
                "]" if depth.last() == Some(&'[') => {
                    depth.pop();
                }
                // A `}` ends its block and with it any bracket the block left open.
                "}" => {
                    if let Some(open) = depth.iter().rposition(|&c| c == '{') {
                        depth.truncate(open);
                    }
                }
                _ => {}
            }
        }
        if t.kind != SyntaxKind::Newline {
            if significant(t) {
                prev = Some(i);
                ended = false;
            }
            continue;
        }
        if ended {
            toks[i].kind = SyntaxKind::LineBreak;
            continue;
        }
        let prev_tok = prev.map(|p| &toks[p]);
        // Text that never closed took the rest of its line with it, a `)` or `]`
        // included. The line is over: its brackets are dropped and this break ends
        // the statement, so the mistake costs this line and not the next ones.
        if prev_tok.is_some_and(SyntaxToken::is_unclosed_text) {
            while matches!(depth.last(), Some('(') | Some('[')) {
                depth.pop();
            }
            ended = true;
            continue;
        }
        let in_brackets = matches!(depth.last(), Some('(') | Some('['));
        let after_continuing = prev_tok
            .is_some_and(|p| p.kind == SyntaxKind::Punct && CONTINUES.contains(&p.text.as_str()));
        if i >= known_until {
            next = (i + 1..toks.len()).find(|&j| significant(&toks[j]));
            known_until = next.unwrap_or(toks.len());
        }
        let next_tok = next.map(|j| &toks[j]);
        let next_leads = next_tok
            .is_some_and(|n| n.kind == SyntaxKind::Punct && LEADS.contains(&n.text.as_str()));
        let method_chain = next_tok
            .is_some_and(|n| n.kind == SyntaxKind::Punct && CHAINS.contains(&n.text.as_str()))
            && prev_tok.is_none_or(|p| p.text != "{")
            && !{
                let at = next.unwrap_or(0);
                if arm.is_none_or(|(line, _)| line != at) {
                    arm = Some((at, line_has_top_arrow(toks, at)));
                }
                arm.is_some_and(|(_, is_arm)| is_arm)
            };
        if in_brackets || after_continuing || next_leads || method_chain {
            toks[i].kind = SyntaxKind::LineBreak;
        } else {
            ended = true;
        }
    }
}

/// Whether the line starting at token `start` has a `=>` outside brackets.
fn line_has_top_arrow(toks: &[SyntaxToken], start: usize) -> bool {
    let mut depth = 0i32;
    for t in &toks[start..] {
        match t.kind {
            SyntaxKind::Newline | SyntaxKind::LineBreak => return false,
            SyntaxKind::Punct => match t.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "=>" if depth == 0 => return true,
                _ => {}
            },
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(SyntaxKind, String)> {
        lex(src)
            .into_iter()
            .filter(|t| !matches!(t.kind, SyntaxKind::Whitespace))
            .map(|t| (t.kind, t.text))
            .collect()
    }

    #[test]
    fn lossless() {
        let src = "component C {\r\n  // hi\n  sync var x = 8min + 2 // tail\n}\n\"unterminated";
        let toks = lex(src);
        let joined: String = toks.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(joined, src);
        let mut pos = 0;
        for t in &toks {
            assert_eq!(t.range.start, pos);
            pos = t.range.end;
        }
    }

    #[test]
    fn newlines_end_statements_unless_the_line_continues() {
        let k = kinds("a = 1 +\n  2\nb(\n x)\nc\n  .d()\n");
        let newlines: Vec<_> = k
            .iter()
            .filter(|(k, _)| *k == SyntaxKind::Newline)
            .collect();
        // after `2`, after `)`, after `.d()`: three statement ends.
        assert_eq!(newlines.len(), 3, "{k:?}");
    }

    #[test]
    fn quantities_and_errors() {
        let k = kinds("8min 18m/s 5x 20:00");
        assert_eq!(k[0].0, SyntaxKind::Quantity);
        assert_eq!(k[1].0, SyntaxKind::Quantity);
        assert_eq!(k[2].0, SyntaxKind::ErrorToken);
        assert_eq!(k[3].0, SyntaxKind::Clock);
    }
}
