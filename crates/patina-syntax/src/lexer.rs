//! Turns Patina source into tokens.
//!
//! Newlines end statements, so the lexer keeps them as tokens, except where a line
//! obviously continues: inside `(` and `[`, after an operator or comma, and before a
//! line that starts with `.name` (a method chain) unless that line is a match arm
//! (it has a top-level `=>`). See docs/grammar.md, "Lexical structure".

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A name: `open`, `Hinge`, `component`. Keywords are names too; the parser decides.
    Word,
    Int,
    Float,
    /// A number with a unit glued on: `8min`, `18m/s`, `90deg`.
    Quantity,
    Str,
    /// `@base:door_creak`
    Asset,
    /// `20:00`
    Clock,
    /// `…`: "something omitted", accepted only in fragments.
    Ellipsis,
    Newline,
    Punct,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    pub line: u32,
    pub col: u32,
}

impl Token {
    pub fn is(&self, punct_or_word: &str) -> bool {
        matches!(self.kind, Kind::Punct | Kind::Word) && self.text == punct_or_word
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            Kind::Newline => write!(f, "end of line"),
            Kind::Eof => write!(f, "end of file"),
            Kind::Str => write!(f, "a string"),
            _ => write!(f, "`{}`", self.text),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LexError {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

const PUNCT: &[&str] = &[
    "=>", "->", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "..", "+=", "-=", "*=", "/=", "=",
    "<", ">", "+", "-", "*", "/", "%", "!", "?", ".", ",", ":", ";", "(", ")", "[", "]", "{", "}",
    "~", "|", "&", "#", "$", "^",
];

/// Units glued to numbers, longest first so `min` wins over `m` [D10, A8].
const UNITS: &[&str] = &[
    "turn", "min", "deg", "rad", "ms", "cm", "s", "t", "m", "h", "d",
];

/// Tokens after which a newline does not end the statement.
const CONTINUES: &[&str] = &[
    "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "&&", "||", "??", "..", "=", "+=",
    "-=", "*=", "/=", "=>", "->", ",", ".", "?.", "div", "until", "down_to", "step",
];

/// Tokens that, starting a line, continue the previous one.
const LEADS: &[&str] = &["&&", "||", "??"];

fn is_word_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub fn lex(src: &str) -> Result<Vec<Token>, LexError> {
    let raw = lex_raw(src)?;
    Ok(join_lines(raw))
}

fn lex_raw(src: &str) -> Result<Vec<Token>, LexError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Token> = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    let mut depth: Vec<char> = Vec::new();

    macro_rules! push {
        ($kind:expr, $text:expr, $l:expr, $c:expr) => {
            out.push(Token {
                kind: $kind,
                text: $text,
                line: $l,
                col: $c,
            })
        };
    }

    while i < chars.len() {
        let c = chars[i];
        let (l0, c0) = (line, col);
        // newlines
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            let in_parens = matches!(depth.last(), Some('(') | Some('['));
            if !in_parens
                && !matches!(out.last(), Some(t) if t.kind == Kind::Newline)
                && !out.is_empty()
            {
                push!(Kind::Newline, "\n".into(), l0, c0);
            }
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        // comments
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        // ellipsis
        if c == '…' {
            push!(Kind::Ellipsis, "…".into(), l0, c0);
            i += 1;
            col += 1;
            continue;
        }
        // strings
        if c == '"' {
            let start = i;
            i += 1;
            col += 1;
            let mut braces = 0;
            loop {
                match chars.get(i) {
                    None | Some('\n') => {
                        return Err(LexError {
                            line: l0,
                            col: c0,
                            message: "this string never ends".into(),
                        });
                    }
                    Some('\\') => {
                        i += 2;
                        col += 2;
                    }
                    Some('{') => {
                        braces += 1;
                        i += 1;
                        col += 1;
                    }
                    Some('}') => {
                        braces -= 1;
                        i += 1;
                        col += 1;
                    }
                    Some('"') if braces <= 0 => {
                        i += 1;
                        col += 1;
                        break;
                    }
                    Some(_) => {
                        i += 1;
                        col += 1;
                    }
                }
            }
            push!(Kind::Str, chars[start..i].iter().collect(), l0, c0);
            continue;
        }
        // assets: @namespace:path
        if c == '@' {
            let start = i;
            let mut j = i + 1;
            while j < chars.len() && (is_word(chars[j]) || chars[j] == '-') {
                j += 1;
            }
            if j > i + 1
                && chars.get(j) == Some(&':')
                && chars.get(j + 1).is_some_and(|&c| is_word(c))
            {
                j += 1;
                while j < chars.len() {
                    let ch = chars[j];
                    let next_is_word = chars.get(j + 1).is_some_and(|&c| is_word(c));
                    if is_word(ch) || ch == '/' || ch == '-' || (ch == '.' && next_is_word) {
                        j += 1;
                    } else {
                        break;
                    }
                }
                col += (j - i) as u32;
                i = j;
                push!(Kind::Asset, chars[start..i].iter().collect(), l0, c0);
                continue;
            }
            return Err(LexError {
                line: l0,
                col: c0,
                message: "`@` must start an asset name like `@base:door_creak`".into(),
            });
        }
        // numbers, quantities, clock times
        if c.is_ascii_digit() {
            let start = i;
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '_') {
                j += 1;
            }
            let mut kind = Kind::Int;
            // clock time 20:00
            if j - start == 2
                && chars.get(j) == Some(&':')
                && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit())
                && chars.get(j + 2).is_some_and(|c| c.is_ascii_digit())
                && !chars.get(j + 3).is_some_and(|c| c.is_ascii_digit())
            {
                j += 3;
                col += (j - i) as u32;
                i = j;
                push!(Kind::Clock, chars[start..i].iter().collect(), l0, c0);
                continue;
            }
            if chars.get(j) == Some(&'.') && chars.get(j + 1).is_some_and(|c| c.is_ascii_digit()) {
                kind = Kind::Float;
                j += 1;
                while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '_') {
                    j += 1;
                }
            }
            if chars.get(j).is_some_and(|&c| is_word_start(c)) {
                let unit = match_unit(&chars, j);
                match unit {
                    Some(len) => {
                        j += len;
                        kind = Kind::Quantity;
                        if chars.get(j) == Some(&'/')
                            && let Some(len2) = match_unit(&chars, j + 1)
                        {
                            j += 1 + len2;
                            // A speed over a time: an acceleration (`9.8m/s/s`).
                            if chars.get(j) == Some(&'/')
                                && let Some(len3) = match_unit(&chars, j + 1)
                            {
                                j += 1 + len3;
                            }
                        }
                    }
                    None => {
                        let mut k = j;
                        while k < chars.len() && is_word(chars[k]) {
                            k += 1;
                        }
                        let word: String = chars[j..k].iter().collect();
                        return Err(LexError {
                            line: l0,
                            col: c0,
                            message: format!(
                                "`{word}` isn't a unit: units are ms s min h d t, deg rad turn, m cm"
                            ),
                        });
                    }
                }
            }
            col += (j - i) as u32;
            i = j;
            push!(kind, chars[start..i].iter().collect(), l0, c0);
            continue;
        }
        // words
        if is_word_start(c) {
            let start = i;
            while i < chars.len() && is_word(chars[i]) {
                i += 1;
                col += 1;
            }
            push!(Kind::Word, chars[start..i].iter().collect(), l0, c0);
            continue;
        }
        // punctuation
        let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if let Some(p) = PUNCT.iter().find(|p| rest.starts_with(**p)) {
            match *p {
                "(" | "[" | "{" => depth.push(p.chars().next().unwrap()),
                ")" | "]" | "}" => {
                    depth.pop();
                }
                _ => {}
            }
            i += p.chars().count();
            col += p.chars().count() as u32;
            push!(Kind::Punct, (*p).to_string(), l0, c0);
            continue;
        }
        return Err(LexError {
            line: l0,
            col: c0,
            message: format!("unexpected character `{c}`"),
        });
    }
    out.push(Token {
        kind: Kind::Eof,
        text: String::new(),
        line,
        col,
    });
    Ok(out)
}

/// The length of the unit starting at `j`, if a whole unit word starts there.
fn match_unit(chars: &[char], j: usize) -> Option<usize> {
    for u in UNITS {
        let n = u.len();
        if j + n <= chars.len()
            && chars[j..j + n].iter().copied().eq(u.chars())
            && !chars.get(j + n).is_some_and(|&c| is_word(c))
        {
            return Some(n);
        }
    }
    None
}

/// Drops newlines where the statement obviously continues.
fn join_lines(raw: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(raw.len());
    for idx in 0..raw.len() {
        let t = &raw[idx];
        if t.kind == Kind::Newline {
            let prev = out.last();
            let after_continuing = prev.is_some_and(|p| {
                matches!(p.kind, Kind::Punct | Kind::Word) && CONTINUES.contains(&p.text.as_str())
            });
            let next = raw.get(idx + 1);
            let next_leads =
                next.is_some_and(|n| n.kind == Kind::Punct && LEADS.contains(&n.text.as_str()));
            let method_chain = next.is_some_and(|n| n.is("."))
                && !line_has_top_arrow(&raw, idx + 1)
                && !prev.is_some_and(|p| p.is("{"));
            if after_continuing || next_leads || method_chain || prev.is_none() {
                continue;
            }
        }
        out.push(t.clone());
    }
    out
}

/// Whether the line starting at `start` has a `=>` outside brackets (a match arm).
fn line_has_top_arrow(raw: &[Token], start: usize) -> bool {
    let mut depth = 0i32;
    for t in &raw[start..] {
        match t.kind {
            Kind::Newline | Kind::Eof => return false,
            Kind::Punct => match t.text.as_str() {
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
