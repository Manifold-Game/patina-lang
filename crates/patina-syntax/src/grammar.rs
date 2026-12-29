//! The tree-building parser: tokens in, a lossless [`SyntaxNode`] tree and the syntax
//! errors out. It never stops at an error: what it cannot read goes into an
//! [`SyntaxKind::Error`] node and parsing resumes at the next line or closing brace, so a
//! half-typed file still has an item tree for the checker and the language server.
//!
//! It knows the core language's words and no host's. A host's words are read by the
//! shape around them, never by their spelling ([`SyntaxKind::KindItem`],
//! [`SyntaxKind::Modifier`], [`SyntaxKind::ContextBlock`], [`SyntaxKind::TriggerFamily`],
//! [`SyntaxKind::TriggerOption`], [`SyntaxKind::VarClause`]): the checker asks the
//! host's surface profile what each one is. So formatting, fuzzing and an editor's
//! syntax features need no host.

use crate::lex::lex_at;
use crate::strings::{BadEscape, Sink, Unclosed, scan};
use crate::text::TextRange;
use crate::tree::{Builder, MAX_NESTING, SyntaxKind as K, SyntaxNode, SyntaxToken};

/// A syntax error: where, what was expected, and its code: [`NOT_PATINA`], or
/// [`TOO_DEEP`] for code nested deeper than [`MAX_NESTING`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    pub range: TextRange,
    pub message: String,
    pub code: &'static str,
    /// What to write instead, in the reader's own code, when the mistake is a
    /// likely one (`8 min` for `8min`, `=` for `==` in a condition).
    pub help: Option<String>,
    /// The edit that makes the help's change, offered as a quick fix.
    pub fix: Option<SyntaxFix>,
}

/// A syntax error's quick fix: the text at `range` replaced with `insert`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxFix {
    pub title: String,
    pub range: TextRange,
    pub insert: String,
}

impl SyntaxError {
    /// A syntax error with no help.
    pub fn new(code: &'static str, range: TextRange, message: impl Into<String>) -> Self {
        SyntaxError {
            range,
            message: message.into(),
            code,
            help: None,
            fix: None,
        }
    }
}

/// The code of a syntax error: the text doesn't have the shape of Patina.
pub const NOT_PATINA: &str = "P0101";
/// The code of code nested more than [`MAX_NESTING`] levels deep.
pub const TOO_DEEP: &str = "P0102";

/// The code of a number glued to a word that is no unit (`30x`, `5%`) [P0902].
pub const UNKNOWN_UNIT: &str = "P0902";

/// The code of a trait's function written `internal` in the trait (P0429).
pub const TRAIT_FN_INTERNAL: &str = "P0429";

/// A parsed file: its tree and its syntax errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parse {
    pub tree: SyntaxNode,
    pub errors: Vec<SyntaxError>,
}

pub fn parse_file(src: &str) -> Parse {
    let mut p = Parser::new(src, 0, 0, false);
    p.builder.start(K::SourceFile);
    p.file();
    p.flush_all();
    let tree = p.builder.root(p.end);
    Parse {
        tree,
        errors: p.errors,
    }
}

/// [`parse_expr_at`] for text that stands alone: offset 0, no nesting around it.
pub fn parse_expr(src: &str) -> Parse {
    parse_expr_at(src, 0, 0)
}

/// Parse one expression: the inside of a `{…}` in text, which the tree parser puts in
/// a [`K::Interp`] node where the text stands. The tree's root holds the expression.
///
/// - `offset` is where `src` starts in its file, so every range in the tree and in the
///   errors is the file's.
/// - `depth` is the nesting depth of the text literal the piece came from: the piece's
///   own nodes count from there, so [`MAX_NESTING`] holds through `"{…}"` and through
///   text nested in text. A caller that recurses once per expression passes how deep it
///   is in that recursion.
///
/// The end of the piece is the `}` that closes it, and errors say so.
pub fn parse_expr_at(src: &str, offset: u32, depth: usize) -> Parse {
    let mut p = Parser::new(src, offset, depth, true);
    p.builder.start(K::SourceFile);
    p.expr();
    if !p.at_eof() {
        let found = p.found();
        p.error_here(format!("expected the end of the value, found {found}"));
    }
    p.flush_all();
    let tree = p.builder.root(p.end);
    Parse {
        tree,
        errors: p.errors,
    }
}

/// Whether a text literal holds a `{…}`: an unescaped `{` and the `}` that closes it.
fn interpolates(text: &str) -> bool {
    struct Seen(bool);
    impl Sink for Seen {
        fn interpolation(&mut self, _open: usize, _close: usize) {
            self.0 = true;
        }
    }
    let mut seen = Seen(false);
    scan(text, &mut seen);
    seen.0
}

/// Binary operators by binding power (higher binds tighter) [grammar, Expressions].
fn binary_power(text: &str) -> Option<u8> {
    Some(match text {
        "??" => 1,
        "||" => 2,
        "&&" => 3,
        // `wave in 15..20`: whether a value is in a range [T4].
        "==" | "!=" | "<" | "<=" | ">" | ">=" | "in" => 4,
        // `1..20`: looser than arithmetic, so `1..5 + n * 2` counts to `5 + n * 2`;
        // `0 until n`, `3 down_to 1`, and `0..100 step 10`, which is `(0..100) step
        // 10` [T4]. Each word is an operator only where one stands.
        ".." | "until" | "down_to" | "step" => 5,
        "+" | "-" => 6,
        "*" | "/" | "%" | "div" => 7,
        _ => return None,
    })
}

const ASSIGN_OPS: &[&str] = &["=", "+=", "-=", "*=", "/="];

/// Words that start a member or statement: recovery stops before one that starts a
/// line, so a broken line never swallows the handler after it. A host's declaration
/// or modifier starts one too, by its shape ([`Parser::at_host_anchor`]).
const ANCHORS: &[&str] = &[
    "on", "var", "let", "if", "return", "needs", "event", "emit", "fn", "pub", "enum", "host",
    "fail", "while", "for", "defer", "wait", "break", "continue",
];

struct Parser {
    tokens: Vec<SyntaxToken>,
    /// The next significant token.
    pos: usize,
    /// Tokens before this index are in the tree.
    emitted: usize,
    builder: Builder,
    errors: Vec<SyntaxError>,
    end: u32,
    /// `(` the parser has opened in the block it is in and will close itself; recovery
    /// stops before a `)` only while this is above zero.
    parens: u32,
    /// The same for `[`.
    brackets: u32,
    /// The code being read is nested too deeply and has been reported: no more
    /// errors until something fits again ([`Self::fits`]).
    too_deep: bool,
    /// Text on this line never closed and has been reported. It took the rest of the
    /// line with it, so whatever else seems missing here is that same mistake: no
    /// more errors until the line ends.
    quiet_line: bool,
    /// What stands after the last token: the end of the file, or the `}` that closes
    /// the interpolation being read.
    piece: bool,
    /// The head of a `wait first` arm, or a match arm's `where`, is being read:
    /// `name =>` there is the arm, not a closure.
    arm_head: bool,
    /// A `deprecated("…")` or a mark read before an item or a member
    /// ([`Self::prefixes`]): the node that starts next starts before it [X6;
    /// crossmod-1 I].
    marked: Option<crate::tree::Checkpoint>,
}

/// The core's items that modifiers may stand before (`unique struct`): words that
/// end a run of modifiers, though each may be a name elsewhere.
const MODIFIED_ITEMS: &[&str] = &["struct", "trait", "enum"];

/// The core's member keywords: what a run of modifiers stands before in a member.
const MEMBER_WORDS: &[&str] = &["var", "let", "on", "event", "fn", "needs"];

/// How a declaration of a host's kind is written after its word, as the token after
/// its name says ([`SyntaxKind::KindItem`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `W Name: Traits { members }`.
    Body,
    /// `W for Type { members }`.
    For,
    /// `W Name in "folder/"`.
    InFolder,
    /// `W Name` alone on its line.
    Bare,
}

/// A run of modifiers ahead ([`Parser::modifiers_ahead`]): how many, the index
/// (counted by [`Parser::peek_nth`]) of the token after them, and whether the last
/// had a word in brackets.
#[derive(Clone, Copy, Debug)]
struct Run {
    count: usize,
    next: usize,
    last_has_arg: bool,
}

/// The brackets the parser is waiting to close, set aside while it reads a `{ … }`.
struct Awaited {
    parens: u32,
    brackets: u32,
}

impl Parser {
    /// A parser over `src`, which starts at byte `base` of its file, with `depth`
    /// levels of nesting already around it.
    fn new(src: &str, base: u32, depth: usize, piece: bool) -> Self {
        Parser {
            tokens: lex_at(src, base),
            pos: 0,
            emitted: 0,
            builder: Builder::nested(depth),
            errors: Vec::new(),
            end: base + src.len() as u32,
            parens: 0,
            brackets: 0,
            too_deep: false,
            quiet_line: false,
            piece,
            arm_head: false,
            marked: None,
        }
    }

    // ---- tokens ------------------------------------------------------------------------

    fn skip_trivia(&mut self) {
        while self.pos < self.tokens.len() && self.tokens[self.pos].kind.is_trivia() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<&SyntaxToken> {
        self.skip_trivia();
        self.tokens.get(self.pos)
    }

    fn peek_nth(&mut self, n: usize) -> Option<&SyntaxToken> {
        self.skip_trivia();
        let mut i = self.pos;
        let mut seen = 0;
        while i < self.tokens.len() {
            if !self.tokens[i].kind.is_trivia() {
                if seen == n {
                    return Some(&self.tokens[i]);
                }
                seen += 1;
            }
            i += 1;
        }
        None
    }

    fn at(&mut self, text: &str) -> bool {
        self.peek()
            .is_some_and(|t| matches!(t.kind, K::Punct | K::Ident) && t.text == text)
    }

    fn at_kind(&mut self, kind: K) -> bool {
        self.peek().is_some_and(|t| t.kind == kind)
    }

    fn at_eof(&mut self) -> bool {
        self.peek().is_none()
    }

    /// Whether the next token touches the one before it: nothing between them, not
    /// even a space.
    fn glued(&mut self) -> bool {
        self.skip_trivia();
        self.pos > 0 && !self.tokens[self.pos - 1].kind.is_trivia()
    }

    fn at_newline(&mut self) -> bool {
        self.at_kind(K::Newline)
    }

    /// Put the trivia before the next token into the open node.
    fn flush_trivia(&mut self) {
        self.skip_trivia();
        while self.emitted < self.pos {
            let t = self.tokens[self.emitted].clone();
            self.builder.token(t);
            self.emitted += 1;
        }
    }

    fn flush_all(&mut self) {
        while self.emitted < self.tokens.len() {
            self.check_text(self.emitted);
            let t = self.tokens[self.emitted].clone();
            self.builder.token(t);
            self.emitted += 1;
        }
    }

    /// Text with `{…}` in it, where a value stands [C11; FL C33]: a
    /// [`K::Text`] node of the text as written ([`K::TextPiece`]s) and an [`K::Interp`]
    /// for each `{…}`, whose code is read as [`parse_expr_at`] reads a piece (from its
    /// offset in the file, nesting on from the text, its errors the file's) and put in
    /// the tree where it stands. Every byte of the literal is in one token, so the tree
    /// still prints back to the file.
    fn text_literal(&mut self) {
        self.flush_trivia();
        let i = self.pos;
        self.check_text(i);
        let t = self.tokens[i].clone();
        self.pos += 1;
        self.emitted = self.pos;
        struct Pieces(Vec<(usize, usize)>);
        impl Sink for Pieces {
            fn interpolation(&mut self, open: usize, close: usize) {
                self.0.push((open, close));
            }
        }
        let mut pieces = Pieces(Vec::new());
        scan(&t.text, &mut pieces);
        let base = t.range.start;
        let token = |kind: K, from: usize, to: usize| SyntaxToken {
            kind,
            range: TextRange::new(base + from as u32, base + to as u32),
            text: t.text[from..to].to_string(),
        };
        self.builder.start(K::Text);
        let mut at = 0;
        for (open, close) in pieces.0 {
            if open > at {
                self.builder.token(token(K::TextPiece, at, open));
            }
            self.builder.start(K::Interp);
            self.builder.token(token(K::InterpOpen, open, open + 1));
            let mut piece = parse_expr_at(
                &t.text[open + 1..close],
                base + open as u32 + 1,
                self.builder.nesting(),
            );
            self.errors.append(&mut piece.errors);
            for child in std::mem::take(&mut piece.tree.children) {
                self.builder.element(child);
            }
            self.builder.token(token(K::InterpClose, close, close + 1));
            self.builder.finish(base + close as u32 + 1);
            at = close + 1;
        }
        if at < t.text.len() {
            self.builder.token(token(K::TextPiece, at, t.text.len()));
        }
        self.builder.finish(t.range.end);
    }

    fn bump(&mut self) {
        self.flush_trivia();
        if self.pos < self.tokens.len() {
            self.check_text(self.pos);
            if self.tokens[self.pos].kind == K::Newline {
                self.quiet_line = false;
            }
            let t = self.tokens[self.pos].clone();
            self.builder.token(t);
            self.pos += 1;
            self.emitted = self.pos;
        }
    }

    /// Report what is wrong inside the text literal at token `i`, if it is one: each
    /// wrong escape at the escape, and why the literal never closed, at the quote, the
    /// brace or the backslash that is to blame. Every token passes here once on its
    /// way into the tree, so a literal is checked wherever it stands.
    fn check_text(&mut self, i: usize) {
        let t = &self.tokens[i];
        if !(t.kind == K::Str || t.is_unclosed_text()) || self.too_deep || self.quiet_line {
            return;
        }
        struct Wrong(Vec<(usize, usize, BadEscape)>);
        impl Sink for Wrong {
            fn bad_escape(&mut self, start: usize, end: usize, why: BadEscape) {
                self.0.push((start, end, why));
            }
        }
        let mut wrong = Wrong(Vec::new());
        let end = scan(&t.text, &mut wrong);
        let at = |from: usize, to: usize| {
            TextRange::new(t.range.start + from as u32, t.range.start + to as u32)
        };
        let mut found: Vec<SyntaxError> = wrong
            .0
            .iter()
            .map(|&(from, to, why)| {
                let written = &t.text[from..to];
                let message = match why {
                    BadEscape::Unknown(_) => format!(
                        "`{written}` is not an escape: a string knows `\\n`, `\\t`, `\\\"`, `\\\\`, `\\{{`, `\\}}` and `\\u{{…}}`"
                    ),
                    BadEscape::UnicodeShape => format!(
                        "`{written}` is not an escape: `\\u` takes a character's number in braces, 1 to 6 hex digits, as in `\\u{{e9}}`"
                    ),
                    BadEscape::NotACharacter => {
                        format!("`{written}` is not an escape: no character has that number")
                    }
                };
                SyntaxError::new(NOT_PATINA, at(from, to), message)
            })
            .collect();
        let unclosed = end.unclosed.map(|(why, from)| SyntaxError {
            code: NOT_PATINA,
            range: at(from, from + 1),
            help: None,
            fix: None,
            message: match why {
                Unclosed::Quote => "this string never ends: add the closing `\"`".to_string(),
                Unclosed::Brace => "this `{` starts a value that never ends: close it with `}`, or write `\\{` for a plain brace".to_string(),
                Unclosed::Backslash => "a `\\` can't be the last thing on a line: a string does not continue on the next line".to_string(),
            },
        });
        if let Some(e) = unclosed {
            // An error already at the opening quote ("expected …, found this") is
            // this mistake seen from outside: the reason replaces it.
            if self
                .errors
                .last()
                .is_some_and(|last| last.range.start == e.range.start)
            {
                self.errors.pop();
            }
            found.push(e);
            found.sort_by_key(|e| e.range.start);
            self.quiet_line = true;
        }
        self.errors.extend(found);
    }

    /// A line continues when it ends with an operator. For punctuation the lexer has
    /// already made the break after it trivia; for a word (`div`) only the parser
    /// knows it was an operator and not a name, so it does the same here, having just
    /// taken the word as one.
    fn continue_line(&mut self) {
        self.skip_trivia();
        if let Some(t) = self.tokens.get_mut(self.pos)
            && t.kind == K::Newline
        {
            t.kind = K::LineBreak;
        }
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.at(text) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn start(&mut self, kind: K) {
        self.flush_trivia();
        match self.marked.take() {
            Some(cp) => self.builder.start_at(cp, kind),
            None => self.builder.start(kind),
        }
    }

    /// What may stand before an item or a member, each on its line or the one before,
    /// read into the node of what it marks, which starts next: `deprecated("why")`
    /// [X6; crossmod-1 I], and an interface's marks (`@waits`, `@key(belts:conveyor)`,
    /// [`K::Mark`]), in any order.
    fn prefixes(&mut self) {
        let mut cp = None;
        loop {
            let deprecated =
                self.at("deprecated") && self.peek_nth(1).is_some_and(|t| t.text == "(");
            if !deprecated && !self.at_kind(K::MarkWord) {
                break;
            }
            if cp.is_none() {
                cp = Some(self.checkpoint());
            }
            if deprecated {
                self.deprecation();
            } else {
                self.mark();
            }
            while self.at_newline() {
                self.bump();
            }
        }
        if cp.is_some() {
            self.marked = cp;
        }
    }

    /// `deprecated("why")`, its word at the parser.
    fn deprecation(&mut self) {
        self.bump();
        self.bump();
        if self.at_kind(K::Str) {
            self.bump();
        } else if !self.at(")") {
            let found = self.found();
            self.error_here(format!(
                "expected why it is deprecated, as a string, found {found}"
            ));
        }
        self.expect(")");
    }

    /// A mark ([`K::Mark`]), its word at the parser: the word, then what it names in
    /// brackets touching it (`@reads(count, Entity.position)`), read as they are
    /// written up to the bracket that closes them on the line.
    fn mark(&mut self) {
        self.flush_trivia();
        self.builder.start(K::Mark);
        self.bump();
        if self.at("(") && self.glued() {
            self.bump();
            let mut depth = 0u32;
            loop {
                if self.at_eof() || self.at_newline() {
                    let found = self.found();
                    self.error_here(format!("expected `)` to close the mark, found {found}"));
                    break;
                }
                if self.at(")") && depth == 0 {
                    self.bump();
                    break;
                }
                if self.at("(") {
                    depth += 1;
                } else if self.at(")") {
                    depth -= 1;
                }
                self.bump();
            }
        }
        self.finish();
    }

    fn finish(&mut self) {
        let at = self.tokens[..self.emitted]
            .last()
            .map_or(0, |t| t.range.end);
        self.builder.finish(at);
    }

    fn checkpoint(&mut self) -> crate::tree::Checkpoint {
        self.flush_trivia();
        self.builder.checkpoint()
    }

    fn error_here(&mut self, message: impl Into<String>) {
        if self.too_deep || self.quiet_line {
            return;
        }
        let range = match self.peek() {
            Some(t) => t.range,
            None => TextRange::empty(self.end),
        };
        // A second error at the token the last one named is that mistake again, seen
        // by the rule one level out: one mistake, one error.
        if self
            .errors
            .last()
            .is_some_and(|e| e.range.start == range.start)
        {
            return;
        }
        let error = self
            .likely_mistake()
            .unwrap_or_else(|| SyntaxError::new(NOT_PATINA, range, message));
        self.push_error(error);
    }

    /// An error of its own code at the next token, said once as [`Self::error_here`]
    /// says one.
    fn error_coded(&mut self, code: &'static str, message: String) {
        let range = match self.peek() {
            Some(t) => t.range,
            None => TextRange::empty(self.end),
        };
        self.error_coded_at(code, range, message);
    }

    fn error_coded_at(&mut self, code: &'static str, range: TextRange, message: String) {
        if self.too_deep || self.quiet_line {
            return;
        }
        if self
            .errors
            .last()
            .is_some_and(|e| e.range.start == range.start)
        {
            return;
        }
        self.errors.push(SyntaxError::new(code, range, message));
    }

    /// The likeliest mistake at the next token, said with its fix, when the parser
    /// sees one there: a unit apart from its number (`8 min`), or a string that a
    /// `"` meant to be inside it ended (`"She says "hi""`). None for anything else,
    /// which the caller's "expected …" says.
    fn likely_mistake(&mut self) -> Option<SyntaxError> {
        self.peek()?;
        let at = self.pos;
        let t = &self.tokens[at];
        // `8 min`: a unit touches its number.
        if t.kind == K::Ident
            && crate::lex::UNITS.contains(&t.text.as_str())
            && at >= 2
            && self.tokens[at - 1].kind == K::Whitespace
            && matches!(self.tokens[at - 2].kind, K::Int | K::Float)
            && self.tokens.get(at + 1).is_none_or(|n| n.text != "(")
        {
            let number = &self.tokens[at - 2];
            let glued = format!("{}{}", number.text, t.text);
            let whole = TextRange::new(number.range.start, t.range.end);
            return Some(SyntaxError {
                range: t.range,
                message: format!("`{}` is a unit, and a unit touches its number", t.text),
                code: NOT_PATINA,
                help: Some(format!("write `{glued}`, without a space")),
                fix: Some(SyntaxFix {
                    title: format!("write `{glued}`"),
                    range: whole,
                    insert: glued,
                }),
            });
        }
        // `let pocket money = 5`: a name with a space in it.
        if t.kind == K::Ident
            && at >= 4
            && self.tokens[at - 1].kind == K::Whitespace
            && self.tokens[at - 2].kind == K::Ident
            && self.tokens[at - 3].kind == K::Whitespace
            && matches!(self.tokens[at - 4].text.as_str(), "let" | "var")
            && !is_reserved(&t.text)
        {
            let first = &self.tokens[at - 2];
            let joined = format!("{}_{}", first.text, t.text);
            let whole = TextRange::new(first.range.start, t.range.end);
            return Some(SyntaxError {
                range: t.range,
                message: "a name can't have a space in it".to_string(),
                code: NOT_PATINA,
                help: Some(format!("join the words with `_`: `{joined}`")),
                fix: Some(SyntaxFix {
                    title: format!("write `{joined}`"),
                    range: whole,
                    insert: joined,
                }),
            });
        }
        // `"She says "hi""`: the `"` before `hi` ended the string.
        if matches!(t.kind, K::Ident | K::Str | K::Int | K::Float)
            && at >= 1
            && self.tokens[at - 1].kind == K::Str
        {
            let opened = at - 1;
            let quote = TextRange::new(
                self.tokens[opened].range.end - 1,
                self.tokens[opened].range.end,
            );
            let message = if t.kind == K::Str {
                "this `\"` ends the string, and the next `\"` starts another".to_string()
            } else {
                format!("this `\"` ends the string, so `{}` is outside it", t.text)
            };
            // The string as it was meant: from its opening quote to the last quote
            // on the line before what ends the value, each quote inside escaped.
            let mut last = None;
            let mut j = at;
            while let Some(n) = self.tokens.get(j) {
                let ends = matches!(n.kind, K::Newline | K::LineBreak)
                    || (n.kind == K::Punct
                        && matches!(n.text.as_str(), "," | ")" | "]" | "}" | ";"));
                if ends {
                    break;
                }
                if n.kind == K::Str {
                    last = Some(j);
                }
                j += 1;
            }
            let meant = last.map(|last| {
                let written: String = self.tokens[opened..=last]
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect();
                let range =
                    TextRange::new(self.tokens[opened].range.start, self.tokens[last].range.end);
                (range, escape_inner_quotes(&written))
            });
            let mut e = SyntaxError::new(NOT_PATINA, quote, message);
            e.help = Some(match &meant {
                Some((_, m)) => format!("to put a `\"` inside a string, write `\\\"`: `{m}`"),
                None => "to put a `\"` inside a string, write `\\\"`".to_string(),
            });
            e.fix = meant.map(|(range, insert)| SyntaxFix {
                title: "escape the quotes inside the string".to_string(),
                range,
                insert,
            });
            return Some(e);
        }
        self.other_languages_word(at)
    }

    /// A word or sign of another language at the token `at`, said with what Patina
    /// writes for it: `a and b`, `elif`, `a ? b : c`, `# a comment`, `'text'`.
    fn other_languages_word(&self, at: usize) -> Option<SyntaxError> {
        let t = &self.tokens[at];
        let before = self.tokens[..at].iter().rev().find(|t| !t.kind.is_trivia());
        let follows =
            before.is_some_and(|b| !matches!(b.kind, K::Newline | K::LineBreak) && b.text != "{");
        let after = self.tokens[at + 1..].iter().find(|t| !t.kind.is_trivia());
        let said = |range: TextRange, message: &str, help: &str, fix: Option<&str>| {
            let mut e = SyntaxError::new(NOT_PATINA, range, message.to_string());
            e.help = Some(help.to_string());
            e.fix = fix.map(|insert| SyntaxFix {
                title: match insert {
                    "" => "take it out".to_string(),
                    _ => format!("write `{insert}`"),
                },
                range,
                insert: insert.to_string(),
            });
            Some(e)
        };
        match t.text.as_str() {
            "and" if follows => said(
                t.range,
                "Patina writes `&&` for \"and\"",
                "`a && b` is true when both are",
                Some("&&"),
            ),
            "or" if follows => said(
                t.range,
                "Patina writes `||` for \"or\"",
                "`a || b` is true when either is",
                Some("||"),
            ),
            "elif" | "elsif" | "elseif" if before.is_some_and(|b| b.text == "}") => {
                let message = format!("there is no `{}` in Patina: write `else if`", t.text);
                said(
                    t.range,
                    &message,
                    "`if a { … } else if b { … } else { … }`",
                    Some("else if"),
                )
            }
            "then" if follows => said(
                t.range,
                "an `if` has no `then` in Patina",
                "its `{ … }` comes straight after the condition: `if a { … }`",
                Some(""),
            ),
            // (`Entity? with Health` is a type, whose own rule answers it.)
            "?" if follows && after.is_none_or(|n| n.text != "with") => said(
                t.range,
                "there is no `a ? b : c` in Patina",
                "an `if` is a value: `if a { b } else { c }`",
                None,
            ),
            "#" => said(
                t.range,
                "`#` starts no comment in Patina",
                "a comment starts with `//` and runs to the end of the line",
                Some("//"),
            ),
            "'" => said(
                t.range,
                "text goes between `\"` marks in Patina",
                "write `\"text\"`; a value goes into it in braces: `\"{n} left\"`",
                None,
            ),
            ">" if before.is_some_and(|b| b.text == "<" && b.range.end == t.range.start) => said(
                TextRange::new(t.range.start - 1, t.range.end),
                "Patina writes `!=` for \"isn't equal to\"",
                "`a != b` is true when they differ",
                Some("!="),
            ),
            _ => None,
        }
    }

    /// A line that starts with the word another language declares a local or a
    /// function with (`const q = 3`, `function f() { … }`): one error, with what
    /// Patina writes, and the line is no code the checker reads. Whether it was one.
    fn other_languages_line(&mut self) -> bool {
        let Some(t) = self.peek().filter(|t| t.kind == K::Ident) else {
            return false;
        };
        let (insert, help) = match t.text.as_str() {
            "const" | "local" | "auto" | "val" => (
                "let",
                "`let` names a value that stays as it is, and `var` one that changes",
            ),
            "function" | "func" | "def" | "fun" => (
                "fn",
                "a function is written beside the vars, not inside another's code: `fn name() { … }`",
            ),
            _ => return false,
        };
        let (range, word) = (t.range, t.text.clone());
        if self.peek_nth(1).is_none_or(|n| n.kind != K::Ident) {
            return false;
        }
        let mut e = SyntaxError::new(
            NOT_PATINA,
            range,
            format!("there is no `{word}` in Patina: write `{insert}`"),
        );
        e.help = Some(help.to_string());
        e.fix = Some(SyntaxFix {
            title: format!("write `{insert}`"),
            range,
            insert: insert.to_string(),
        });
        self.push_error(e);
        self.skip_broken(true);
        true
    }

    /// `not a`: the word some languages write for `!`, before the value it turns
    /// round. One error, with the fix, and the value stands as it is. `not(a)` reads as
    /// a call, which the checker answers.
    fn not_word(&mut self) {
        let Some(t) = self.peek().filter(|t| t.text == "not") else {
            return;
        };
        let range = t.range;
        let value = self.peek_nth(1).filter(|n| {
            let word =
                n.kind == K::Ident && !is_reserved(&n.text) && binary_power(&n.text).is_none();
            word || n.text == "!"
        });
        let Some(value) = value else {
            return;
        };
        let whole = TextRange::new(range.start, value.range.start);
        let mut e = SyntaxError::new(NOT_PATINA, range, "Patina writes `!` for \"not\"");
        e.help = Some("`!a` is true when `a` is false".to_string());
        e.fix = Some(SyntaxFix {
            title: "write `!`".to_string(),
            range: whole,
            insert: "!".to_string(),
        });
        self.push_error(e);
        self.start(K::Error);
        self.bump();
        self.finish();
    }

    /// A condition (`if`, `while`): an expression. An `=` after it is the `==` it
    /// most likely meant (`if keys = 3`): one error, with the fix, and the condition
    /// is no value the checker reads, so nothing more is said of it.
    fn condition(&mut self) {
        self.skip_trivia();
        let from = self.pos;
        let cp = self.checkpoint();
        if !self.expr() {
            return;
        }
        if !(self.at("=") && self.at_kind(K::Punct)) {
            return;
        }
        let eq = self.pos;
        let eq_range = self.tokens[eq].range;
        self.builder.start_at(cp, K::Error);
        self.bump();
        self.expr();
        self.finish();
        let text = |tokens: &[SyntaxToken]| -> String {
            tokens
                .iter()
                .map(|t| t.text.as_str())
                .collect::<String>()
                .trim()
                .to_string()
        };
        let (left, right) = (
            text(&self.tokens[from..eq]),
            text(&self.tokens[eq + 1..self.emitted.max(eq + 1)]),
        );
        let meant = format!("{left} == {right}");
        let mut e = SyntaxError::new(
            NOT_PATINA,
            eq_range,
            "`=` puts a value in a var: to compare two values, write `==`",
        );
        e.help = Some(format!("did you mean `{meant}`?"));
        e.fix = Some(SyntaxFix {
            title: "compare with `==`".to_string(),
            range: eq_range,
            insert: "==".to_string(),
        });
        self.push_error(e);
    }

    /// What a `for` goes over. `1 to 3` is the range `1..3` it most likely meant:
    /// one error, with the fix, and the list is no value the checker reads, so
    /// nothing more is said of it.
    fn loop_list(&mut self) {
        self.skip_trivia();
        let from = self.pos;
        let cp = self.checkpoint();
        if !self.expr() {
            return;
        }
        let Some(to) = self.peek().filter(|t| t.kind == K::Ident && t.text == "to") else {
            return;
        };
        let to_range = to.range;
        let to_at = self.pos;
        let end_of_left = self.tokens[..to_at]
            .iter()
            .rev()
            .find(|t| !t.kind.is_trivia())
            .map_or(to_range.start, |t| t.range.end);
        self.builder.start_at(cp, K::Error);
        self.bump();
        self.skip_trivia();
        let right_at = self.pos;
        let right_start = self.peek().map_or(to_range.end, |t| t.range.start);
        self.expr();
        self.finish();
        let text = |tokens: &[SyntaxToken]| -> String {
            tokens
                .iter()
                .map(|t| t.text.as_str())
                .collect::<String>()
                .trim()
                .to_string()
        };
        let left = text(&self.tokens[from..to_at]);
        let right = text(&self.tokens[right_at..self.emitted.max(right_at)]);
        let meant = format!("{left}..{right}");
        let mut e = SyntaxError::new(
            NOT_PATINA,
            to_range,
            format!("Patina counts with `..`, not `to`: write `{meant}`"),
        );
        e.help = Some(format!(
            "`{meant}` counts from {left} up to {right}, {right} included; to stop before {right}, write `{left} until {right}`"
        ));
        e.fix = Some(SyntaxFix {
            title: format!("write `{meant}`"),
            range: TextRange::new(end_of_left, right_start),
            insert: "..".to_string(),
        });
        self.push_error(e);
    }

    /// Push `e` as [`Self::error_here`] says one: not while the line or the code is
    /// already reported, and once at a place.
    fn push_error(&mut self, e: SyntaxError) {
        if self.too_deep || self.quiet_line {
            return;
        }
        if self
            .errors
            .last()
            .is_some_and(|last| last.range.start == e.range.start)
        {
            return;
        }
        self.errors.push(e);
    }

    fn found(&mut self) -> String {
        let piece = self.piece;
        match self.peek() {
            None if piece => "`}`".into(),
            None => "the end of the file".into(),
            Some(t) => match t.kind {
                K::Newline => "the end of the line".into(),
                K::Str => "a string".into(),
                K::ErrorToken if t.is_unclosed_text() => "a string that never ends".into(),
                _ => format!("`{}`", t.text),
            },
        }
    }

    fn expect(&mut self, text: &str) -> bool {
        if self.eat(text) {
            true
        } else {
            let found = self.found();
            self.error_here(format!("expected `{text}`, found {found}"));
            false
        }
    }

    /// Wrap tokens into an error node until a line ends or a block closes.
    fn recover(&mut self, message: impl Into<String>) {
        self.recover_with(message, true);
    }

    /// [`Self::recover`]; `must_progress` takes the next token even when it is one
    /// recovery stops at, for callers whose loop would otherwise not move.
    fn recover_with(&mut self, message: impl Into<String>, must_progress: bool) {
        self.error_here(message);
        self.skip_broken(must_progress);
    }

    /// Put what cannot be read into an error node. It stops, outside any bracket opened
    /// in the skipped code, at a line's end, at a `}`, before a word that starts a
    /// member or statement at the start of a line, and before a `)` or `]` the parser
    /// itself is waiting for.
    ///
    /// Brackets are matched by kind, the way the lexer matches them: a `)` closes only
    /// a `(` opened in the skipped code and a `}` closes through to its `{`. A closer
    /// with nothing to close is a stray: it is skipped like any other token and changes
    /// nothing, so one stray `)` costs its own line and no more.
    fn skip_broken(&mut self, must_progress: bool) {
        let mut open: Vec<u8> = Vec::new();
        let mut node = false;
        while let Some(t) = self.peek() {
            let kind = t.kind;
            let punct = if kind == K::Punct && t.text.len() == 1 {
                t.text.as_bytes().first().copied()
            } else {
                None
            };
            if open.is_empty() {
                if kind == K::Newline || punct == Some(b'}') {
                    break;
                }
                if kind == K::Ident && self.at_line_start() && self.at_anchor() {
                    break;
                }
                if (punct == Some(b')') && self.parens > 0)
                    || (punct == Some(b']') && self.brackets > 0)
                {
                    break;
                }
            }
            match punct {
                Some(b @ (b'(' | b'[' | b'{')) => open.push(b),
                Some(b')') if open.last() == Some(&b'(') => {
                    open.pop();
                }
                Some(b']') if open.last() == Some(&b'[') => {
                    open.pop();
                }
                Some(b'}') => match open.iter().rposition(|&b| b == b'{') {
                    Some(i) => open.truncate(i),
                    // The block around the skipped code closes: the brackets opened
                    // in it never did.
                    None => break,
                },
                _ => {}
            }
            if !node {
                self.start(K::Error);
                node = true;
            }
            self.bump();
        }
        // Always make progress: a token recovery stops at straight away (an anchor
        // word where it can't start anything) is taken into the error node.
        let awaited = (self.parens > 0 && self.at(")")) || (self.brackets > 0 && self.at("]"));
        if must_progress
            && !node
            && !(awaited || self.at_newline() || self.at("}") || self.at_eof())
        {
            self.start(K::Error);
            node = true;
            self.bump();
        }
        if node {
            self.finish();
        }
    }

    /// Whether `levels` more levels of nesting fit under [`MAX_NESTING`] where the
    /// parser stands. When they do not, this is the place the code goes too deep: it
    /// is reported once and the caller skips it. On the way back out the parser meets
    /// more code as deep (the `else` of each `if` it is inside, say), so nothing more
    /// is reported until the member or the body's statement it happened in is over
    /// ([`Self::skip_newlines`]): one over-deep statement, one error.
    fn fits(&mut self, levels: usize) -> bool {
        if self.builder.nesting() + levels <= MAX_NESTING {
            return true;
        }
        if !self.too_deep {
            let range = match self.peek() {
                Some(t) => t.range,
                None => TextRange::empty(self.end),
            };
            self.errors.push(SyntaxError::new(
                TOO_DEEP,
                range,
                format!(
                    "this is nested more than {MAX_NESTING} levels deep: split it up, for example with a `let`"
                ),
            ));
            self.too_deep = true;
        }
        false
    }

    /// Start reading a `{ … }`: a `)` or `]` inside it cannot close a bracket outside
    /// it, so the brackets the parser is waiting to close are set aside.
    fn enter_braces(&mut self) -> Awaited {
        Awaited {
            parens: std::mem::take(&mut self.parens),
            brackets: std::mem::take(&mut self.brackets),
        }
    }

    fn leave_braces(&mut self, outer: Awaited) {
        self.parens = outer.parens;
        self.brackets = outer.brackets;
    }

    /// Take a `(` or `[` the parser will close with [`Self::close`].
    fn open(&mut self) {
        if self.at("(") {
            self.parens += 1;
        } else {
            self.brackets += 1;
        }
        self.bump();
    }

    /// Close a bracket taken with [`Self::open`]. Whatever stands before the closer is
    /// one error and is skipped, so the code after the closer is read as written.
    fn close(&mut self, closer: &str, expected: &str) {
        if !self.at(closer) {
            let found = self.found();
            self.recover_with(format!("expected {expected}, found {found}"), false);
        }
        if closer == ")" {
            self.parens -= 1;
        } else {
            self.brackets -= 1;
        }
        self.eat(closer);
    }

    /// Whether a member or a statement starts at the next token: a core word of
    /// [`ANCHORS`], or a host's word by its shape ([`Self::at_host_anchor`]).
    fn at_anchor(&mut self) -> bool {
        self.peek()
            .is_some_and(|t| t.kind == K::Ident && ANCHORS.contains(&t.text.as_str()))
            || self.at_host_anchor()
    }

    /// Whether a host's modifiers or declaration start here: modifiers before a
    /// member keyword (`predicted on`, `sync(owner) var`), or two or more words
    /// before a `{` or a `:` (`component Door {`, `client component Lamp: Glow {`).
    fn at_host_anchor(&mut self) -> bool {
        let run = self.modifiers_ahead(0);
        if run.count == 0 {
            return false;
        }
        match self.peek_nth(run.next) {
            Some(t) if t.kind == K::Ident => MEMBER_WORDS.contains(&t.text.as_str()),
            Some(t) if t.kind == K::Punct => {
                run.count >= 2 && !run.last_has_arg && (t.text == "{" || t.text == ":")
            }
            _ => false,
        }
    }

    /// Whether a block in one of the host's contexts starts here: a word that is no
    /// keyword, then `{` (`server { … }`). No expression starts so.
    fn at_context_block(&mut self) -> bool {
        self.peek()
            .is_some_and(|t| t.kind == K::Ident && !is_reserved(&t.text))
            && self.peek_nth(1).is_some_and(|t| t.text == "{")
    }

    /// The run of modifiers that starts `n` tokens ahead: words that are no keyword
    /// ([`is_reserved`]), each perhaps with one word in brackets (`sync(owner)`). The
    /// run ends at anything else, a keyword included; what a run stands before
    /// decides what its words are (a declaration's last two words are its kind and
    /// its name).
    fn modifiers_ahead(&mut self, mut n: usize) -> Run {
        let mut run = Run {
            count: 0,
            next: n,
            last_has_arg: false,
        };
        loop {
            let word = self.peek_nth(n).is_some_and(|t| {
                t.kind == K::Ident
                    && !is_reserved(&t.text)
                    && !MODIFIED_ITEMS.contains(&t.text.as_str())
            });
            if !word {
                return run;
            }
            // `sync(owner)`, or `sync()`, which [`Self::modifier`] says is missing
            // its word.
            let open = self.peek_nth(n + 1).is_some_and(|t| t.text == "(");
            let width = if open && self.peek_nth(n + 2).is_some_and(|t| t.text == ")") {
                3
            } else if open
                && self.peek_nth(n + 2).is_some_and(|t| t.kind == K::Ident)
                && self.peek_nth(n + 3).is_some_and(|t| t.text == ")")
            {
                4
            } else {
                1
            };
            let arg = width > 1;
            n += width;
            run = Run {
                count: run.count + 1,
                next: n,
                last_has_arg: arg,
            };
        }
    }

    /// The text of the token `n` ahead, when it is a word.
    fn word_at(&mut self, n: usize) -> Option<String> {
        self.peek_nth(n)
            .filter(|t| t.kind == K::Ident)
            .map(|t| t.text.clone())
    }

    /// One modifier: a word, and perhaps one word in brackets (`sync(owner)`). The
    /// host's surface profile says what it is; a word in brackets that is not a word
    /// is said here.
    fn modifier(&mut self) {
        self.start(K::Modifier);
        let word = self.peek().map(|t| t.text.clone()).unwrap_or_default();
        self.bump();
        if self.at("(") {
            self.bump();
            if self.at_kind(K::Ident) {
                self.bump();
            } else {
                let found = self.found();
                self.error_here(format!("expected a name inside `{word}(…)`, found {found}"));
            }
            self.expect(")");
        }
        self.finish();
    }

    /// `count` modifiers ([`Self::modifier`]).
    fn modifiers(&mut self, count: usize) {
        for _ in 0..count {
            self.modifier();
        }
    }

    /// Whether the next token is the first on its line.
    fn at_line_start(&mut self) -> bool {
        self.skip_trivia();
        self.tokens[..self.pos]
            .iter()
            .rev()
            .find(|t| !matches!(t.kind, K::Whitespace | K::Comment))
            .is_none_or(|t| matches!(t.kind, K::Newline | K::LineBreak))
    }

    fn skip_newlines(&mut self) {
        // Between members, and between the statements of a body, the parser is out of
        // whatever was nested too deeply.
        if self.too_deep && self.builder.nesting() <= 1 {
            self.too_deep = false;
        }
        while self.at_newline() || self.at(";") {
            self.bump();
        }
    }

    /// A statement or member ends at a line end, `;`, before `}`, or at the end.
    fn end_of_statement(&mut self) {
        if self.at_newline() || self.at(";") {
            self.bump();
        } else if !(self.at("}") || self.at_eof()) {
            let found = self.found();
            self.recover_with(
                format!("expected the end of the line, found {found}"),
                false,
            );
        }
    }

    /// A name being declared that code will read bare: a local, a member, a function,
    /// a type. It cannot be a word that never stands as a value ([`is_reserved`]) or
    /// that is a literal: `let return = 5` would declare something no line can use.
    /// One error, and the word is still taken as the name, so nothing after it is
    /// lost.
    ///
    /// Not for parameters, fields and enum cases, which [`Self::name`] reads: a
    /// parameter's name is its label and any word can be a label (`for: time`) [C12];
    /// a field is the label of its struct's literal; a case is written after a `.`.
    fn declared_name(&mut self) -> bool {
        if let Some(t) = self.peek()
            && t.kind == K::Ident
            && (is_reserved(&t.text) || matches!(t.text.as_str(), "true" | "false"))
        {
            let word = t.text.clone();
            self.error_here(format!(
                "`{word}` is a keyword, so it can't be a name: nothing could refer to it"
            ));
        }
        self.name()
    }

    /// Any word as a name: a label, a field, a case, or a name being referred to.
    fn name(&mut self) -> bool {
        if self.at_kind(K::Ident) {
            self.start(K::Name);
            self.bump();
            self.finish();
            true
        } else {
            let found = self.found();
            self.error_here(format!("expected a name, found {found}"));
            false
        }
    }

    // ---- items -------------------------------------------------------------------------

    fn file(&mut self) {
        loop {
            self.marked = None;
            self.skip_newlines();
            if self.at_eof() {
                return;
            }
            self.prefixes();
            self.item();
        }
    }

    /// One item at the top of a file: the core's (`struct`, `trait`, `enum`,
    /// `extend`, `host`, `fn`, `let`, `type`, `import`) by its word, and a host's
    /// declaration ([`K::KindItem`]) by its shape.
    fn item(&mut self) {
        let lead = usize::from(self.at("pub"));
        let run = self.modifiers_ahead(lead);
        let after = self.word_at(run.next);
        match after.as_deref() {
            // Modifiers may stand before a core item: `unique struct Ticket` [A6].
            Some("struct") => return self.struct_item(run.count),
            Some("trait") => return self.trait_item(run.count),
            Some("enum") => return self.enum_item(run.count),
            _ => {}
        }
        if self.at("extend") {
            self.extend_item();
        } else if self.at("host") {
            self.host_item();
        } else if self.at("fn")
            || (self.at("pub") && self.peek_nth(1).is_some_and(|t| t.text == "fn"))
            || self.internal_fn_ahead()
        {
            // A function at the top of a file, which any of the mod's code may
            // call by its name [D4]. `pub` or `internal` on it is read here and
            // refused by the checker (P0419): it isn't offered to other mods yet.
            self.fn_member();
        } else if self.at("let") || self.top_let_ahead() {
            // A constant at the top of a file [D4], written as a setting is; `pub`
            // or `internal` on it as on a function.
            self.setting();
        } else if self.at_type_alias() {
            self.type_alias();
        } else if self.at("import") {
            // `import beltworks.Conveyor as Belt` [D6, X1]: the mod, its name, and
            // the name this file gives it.
            self.start(K::ImportItem);
            self.bump();
            self.name();
            if self.expect(".") {
                self.name();
            }
            if self.eat("as") {
                self.declared_name();
            }
            self.end_of_statement();
            self.finish();
        } else if let Some((shape, modifiers)) = self.kind_item_shape(run) {
            self.kind_item(shape, modifiers);
        } else if self.other_languages_line() {
            // Said, and passed over.
        } else {
            let found = self.found();
            self.recover(format!("expected an item, found {found}"));
            if self.at("}") {
                self.start(K::Error);
                self.bump();
                self.finish();
            }
        }
    }

    /// The shape of the host's declaration the run of words ahead starts, if it
    /// starts one, and how many of the run's words are modifiers. Before `for` the
    /// run's last word is the kind's; before anything else its last two are the
    /// kind's word and the name. A keyword where the name goes is read as the name,
    /// so [`Self::declared_name`] can say why it can't be one; a lone word before
    /// `{` is a declaration whose name is missing.
    fn kind_item_shape(&mut self, run: Run) -> Option<(Shape, usize)> {
        if run.count == 0 || run.last_has_arg {
            return None;
        }
        let word_at =
            |p: &mut Self, n: usize, text: &str| p.peek_nth(n).is_some_and(|t| t.text == text);
        if word_at(self, run.next, "for") {
            return Some((Shape::For, run.count - 1));
        }
        let keyword_name = run.count == 1
            && self.peek_nth(run.next).is_some_and(|t| {
                t.kind == K::Ident
                    && (is_reserved(&t.text) || matches!(t.text.as_str(), "true" | "false"))
            });
        let (follow, modifiers) = if run.count >= 2 {
            (run.next, run.count - 2)
        } else if keyword_name {
            (run.next + 1, 0)
        } else if word_at(self, run.next, "{") {
            return Some((Shape::Body, 0));
        } else {
            return None;
        };
        let line_ends = self.peek_nth(follow).is_none_or(|t| {
            t.kind == K::Newline || (t.kind == K::Punct && (t.text == ";" || t.text == "}"))
        });
        let shape = if word_at(self, follow, "{") || word_at(self, follow, ":") {
            Shape::Body
        } else if word_at(self, follow, "in") {
            Shape::InFolder
        } else if line_ends {
            Shape::Bare
        } else {
            return None;
        };
        Some((shape, modifiers))
    }

    /// A declaration of one of the host's kinds ([`K::KindItem`]), in the shape
    /// [`Self::kind_item_shape`] read: `pub`, its modifiers, its word, then what the
    /// shape says.
    fn kind_item(&mut self, shape: Shape, modifiers: usize) {
        self.start(K::KindItem);
        self.eat("pub");
        self.modifiers(modifiers);
        self.bump();
        match shape {
            Shape::Body => {
                self.declared_name();
                self.trait_list();
                self.members_block();
            }
            Shape::For => {
                self.bump();
                self.type_ref();
                self.members_block();
            }
            Shape::InFolder => {
                self.declared_name();
                self.bump();
                if self.at_kind(K::Str) {
                    self.bump();
                } else {
                    let found = self.found();
                    self.error_here(format!(
                        "expected the folder the files are in, as a string, found {found}"
                    ));
                }
                self.end_of_statement();
            }
            Shape::Bare => {
                self.declared_name();
                self.end_of_statement();
            }
        }
        self.finish();
    }

    /// `{ members }` of a declaration.
    fn members_block(&mut self) {
        if self.expect("{") {
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                self.member();
            }
            self.expect("}");
        }
    }

    /// Whether a type alias starts here: `type Name` or `pub type Name`. `type` is no
    /// keyword: anywhere else it is a name.
    fn at_type_alias(&mut self) -> bool {
        let at = usize::from(self.at("pub"));
        self.peek_nth(at)
            .is_some_and(|t| t.kind == K::Ident && t.text == "type")
            && self.peek_nth(at + 1).is_some_and(|t| t.kind == K::Ident)
    }

    /// `pub type Critter = Entity with Stats, Brain`, `type StoneCritter = Critter
    /// with Stone`: a name for a type and what it carries [F12, F16]. A value filter
    /// is never part of one: `where` goes on a match arm, or is a plain `if` [F13].
    fn type_alias(&mut self) {
        self.start(K::TypeAlias);
        self.eat("pub");
        self.bump();
        self.declared_name();
        if self.expect("=") {
            self.type_ref();
        }
        if self.at("where") {
            self.recover_with(
                "a type alias names a type and its components, never a value filter: put `where` on a match arm, or test the value with `if`",
                false,
            );
        }
        self.end_of_statement();
        self.finish();
    }

    /// `: Motion, Freezable` after a type's name [X3].
    fn trait_list(&mut self) {
        if !self.at(":") {
            return;
        }
        self.start(K::TraitList);
        self.bump();
        loop {
            // `engine.Motion`: the engine's trait, which the mod's own of the name
            // hides [X1; the owner's decision, 2026-12-04].
            let qualified = self.at_kind(K::Ident)
                && self
                    .peek_nth(1)
                    .is_some_and(|t| t.kind == K::Punct && t.text == ".")
                && self.peek_nth(2).is_some_and(|t| t.kind == K::Ident);
            if qualified {
                self.start(K::ModQualifier);
                self.bump();
                self.bump();
                self.finish();
            }
            self.name();
            if !self.eat(",") {
                break;
            }
        }
        self.finish();
    }

    /// `struct Pull: Motion { toward: Vec3 … fn step(…) { … } }` [A4], after `pub`
    /// and `modifiers` modifiers (`unique struct Ticket` [A6; lang-core-4]).
    fn struct_item(&mut self, modifiers: usize) {
        self.start(K::StructItem);
        self.eat("pub");
        self.modifiers(modifiers);
        self.bump();
        self.declared_name();
        self.trait_list();
        // `was Collect`: the names it had, newest first, so values saved under them
        // read back as it [Q7; versioning-1].
        if self.at("was") {
            self.start(K::WasClause);
            self.bump();
            self.name();
            while self.eat(",") {
                self.name();
            }
            self.finish();
        }
        if self.expect("{") {
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                // A field or a function may be marked, as a unit's members are
                // [X6].
                self.prefixes();
                let run = self.modifiers_ahead(0);
                let modified = run.count >= 2
                    && !run.last_has_arg
                    && self.peek_nth(run.next).is_some_and(|t| t.text == ":");
                if self.at("fn")
                    || (self.at("pub") && self.peek_nth(1).is_some_and(|t| t.text == "fn"))
                {
                    self.fn_member();
                } else if modified
                    || self.at_kind(K::Ident) && self.peek_nth(1).is_some_and(|t| t.text == ":")
                {
                    self.start(K::FieldMember);
                    // `any requires_any: [ref Quest]`: modifiers before a field's name
                    // and its `:` [Q39]. A word alone before `:` is the name: `any:
                    // int` is a field called `any`.
                    if modified {
                        self.modifiers(run.count - 1);
                    }
                    self.name();
                    self.bump();
                    self.type_ref();
                    if self.eat("=") {
                        self.expr();
                    }
                    // A `,` or the end of the line parts fields, as it parts enum
                    // cases: `struct Pos { x: int, y: int }` [A4].
                    if !self.eat(",") {
                        self.end_of_statement();
                    }
                    self.finish();
                } else {
                    let found = self.found();
                    self.recover(format!(
                        "expected a field (`name: Type`) or a function, found {found}"
                    ));
                }
                self.marked = None;
            }
            self.expect("}");
        }
        self.finish();
    }

    /// `value trait Motion { fn step(body: Body, input: StepInput) -> Step }` [X3].
    fn trait_item(&mut self, modifiers: usize) {
        self.start(K::TraitItem);
        self.eat("pub");
        self.modifiers(modifiers);
        self.bump();
        self.declared_name();
        if self.expect("{") {
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                // A function or an event may be marked, as a unit's members
                // are [X6].
                self.prefixes();
                // `internal fn` in a trait: a trait's function is as open as the
                // trait, so the word is refused where it is written, and the
                // function read on.
                if self.at("internal") && self.peek_nth(1).is_some_and(|t| t.text == "fn") {
                    let at = self.peek().map(|t| t.range).unwrap_or_default();
                    self.error_coded_at(
                        TRAIT_FN_INTERNAL,
                        at,
                        "a trait's function is as open as the trait, so it can't be `internal`"
                            .to_string(),
                    );
                    self.bump();
                }
                if self.at("fn") {
                    self.fn_member();
                } else if self.at("event") {
                    self.start(K::EventMember);
                    self.bump();
                    self.declared_name();
                    if self.at("(") {
                        self.param_list(false);
                    }
                    self.end_of_statement();
                    self.finish();
                } else {
                    let found = self.found();
                    self.recover(format!("expected `fn` or `event`, found {found}"));
                }
                self.marked = None;
            }
            self.expect("}");
        }
        self.finish();
    }

    /// `extend Motions { pub fn pull(…) { … } }`: functions added to a type.
    fn extend_item(&mut self) {
        self.start(K::ExtendItem);
        self.bump();
        self.name();
        // `extend beltworks.Conveyor: Freezable` names a type of another mod.
        while self.at(".") {
            self.bump();
            self.name();
        }
        self.trait_list();
        if self.expect("{") {
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                // A function may be marked, as a unit's members are.
                self.prefixes();
                if self.at("fn")
                    || (self.at("pub") && self.peek_nth(1).is_some_and(|t| t.text == "fn"))
                {
                    self.fn_member();
                } else {
                    let found = self.found();
                    self.recover(format!("expected a function, found {found}"));
                }
                self.marked = None;
            }
            self.expect("}");
        }
        self.finish();
    }

    fn member(&mut self) {
        self.prefixes();
        self.member_marked();
        self.marked = None;
    }

    fn member_marked(&mut self) {
        if self.at("upgrade") && self.peek_nth(1).is_some_and(|t| t.text == "(") {
            return self.upgrade_member();
        }
        if self.internal_fn_ahead() {
            return self.fn_member();
        }
        // `pub`, then the host's modifiers (`sync(owner) var`, `predicted on`), then
        // the member's keyword.
        let lead = usize::from(self.at("pub"));
        let run = self.modifiers_ahead(lead);
        match self.word_at(run.next).as_deref() {
            Some("var") => self.var_member(run.count),
            Some("event") => self.event_member(run.count),
            Some("on") if lead == 0 => self.handler(run.count),
            Some("let") if run.count == 0 => {
                // `pub let speed = 2m/s`: a setting other mods read [X4].
                self.setting();
            }
            Some("fn") if run.count == 0 => self.fn_member(),
            Some("needs") if lead + run.count == 0 => {
                self.start(K::NeedsMember);
                self.bump();
                self.declared_name();
                if self.expect(":") {
                    self.type_ref();
                }
                self.end_of_statement();
                self.finish();
            }
            _ if self.other_languages_line() => {}
            _ => {
                let found = self.found();
                self.recover(format!(
                    "expected a member (`var`, `let`, `on`, `fn` or `needs`), found {found}"
                ));
            }
        }
    }

    /// `event opened`, `event died(by: Entity)`, after `pub` and `modifiers`
    /// modifiers (`sync(owner) event`).
    fn event_member(&mut self, modifiers: usize) {
        self.start(K::EventMember);
        self.eat("pub");
        self.modifiers(modifiers);
        self.bump();
        self.declared_name();
        if self.at("(") {
            self.param_list(false);
        }
        self.end_of_statement();
        self.finish();
    }

    /// `pub let` or `internal let` ahead, at the top of a file [D4].
    fn top_let_ahead(&mut self) -> bool {
        (self.at("pub") || self.at("internal")) && self.peek_nth(1).is_some_and(|t| t.text == "let")
    }

    /// `internal fn` ahead, or `pub internal fn`: a unit's function every
    /// unit of its mod may call, and no other mod (`internal` is a keyword only
    /// before `fn`, as `deprecated(…)` is before an item).
    fn internal_fn_ahead(&mut self) -> bool {
        let at = usize::from(self.at("pub"));
        self.peek_nth(at).is_some_and(|t| t.text == "internal")
            && self.peek_nth(at + 1).is_some_and(|t| t.text == "fn")
    }

    fn fn_member(&mut self) {
        self.start(K::FnMember);
        let public = self.eat("pub");
        // `internal fn`: its mod's units may call it, no other mod.
        if self.at("internal") && self.peek_nth(1).is_some_and(|t| t.text == "fn") {
            if public {
                self.error_here(
                    "a function is `pub` or `internal`, not both: `internal fn` is called by every component of its mod and by no other mod"
                        .to_string(),
                );
            }
            self.bump();
        }
        self.bump();
        self.declared_name();
        if self.at("(") {
            self.param_list(false);
        } else {
            let found = self.found();
            self.error_here(format!(
                "expected `(` after the function's name, found {found}"
            ));
        }
        if self.at("->") {
            self.start(K::RetType);
            self.bump();
            self.type_ref();
            self.finish();
        }
        if self.at("fails") {
            self.start(K::FailsClause);
            self.bump();
            self.type_ref();
            self.finish();
        }
        // `fn give(to: Player) acts`: it may change the world [Q5].
        if self.at("acts") {
            self.start(K::ActsMark);
            self.bump();
            self.finish();
        }
        if self.at("{") {
            self.block();
        } else if self.eat("=>") {
            self.expr();
            self.end_of_statement();
        } else if self.at_newline() || self.at("}") || self.at(";") || self.at_eof() {
            // A signature alone: a trait's function, which the types offering the
            // trait write [X3]. The checker says where one needs a body.
            self.end_of_statement();
        } else {
            let found = self.found();
            self.recover(format!(
                "expected `{{` to start the function, found {found}"
            ));
        }
        self.finish();
    }

    fn enum_item(&mut self, modifiers: usize) {
        self.start(K::EnumItem);
        self.eat("pub");
        self.modifiers(modifiers);
        self.bump();
        self.declared_name();
        if self.expect("{") {
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                self.start(K::EnumCase);
                self.name();
                if self.at("(") {
                    self.param_list(true);
                }
                // `rain was drizzle`, `storm was [gale, squall]`: the names it had,
                // newest first; several in brackets, as commas part the cases
                // [O5; versioning-1].
                if self.at("was") {
                    self.start(K::WasClause);
                    self.bump();
                    if self.eat("[") {
                        self.name();
                        while self.eat(",") {
                            self.name();
                        }
                        self.expect("]");
                    } else {
                        self.name();
                    }
                    self.finish();
                }
                self.finish();
                if !self.eat(",") && !self.at_newline() && !self.at("}") {
                    let found = self.found();
                    self.recover(format!("expected `,` between cases, found {found}"));
                }
            }
            self.expect("}");
        }
        self.finish();
    }

    /// A host prelude item (the surface a host ships in its prelude):
    /// `host type Item: asset(item)`, `host fn Player.tell(message: text) = "Player.tell"`,
    /// `host let Player.inventory: Inventory = "Player.inventory"`,
    /// `host event use(user: Entity, only: Player) = "Entity.interacted"`,
    /// `host set Brain.keep_awake: bool = "Brain.keep_awake"`.
    fn host_item(&mut self) {
        self.start(K::HostItem);
        self.bump();
        let kind = self.peek().map(|t| t.text.clone()).unwrap_or_default();
        match kind.as_str() {
            "type" | "fn" | "let" | "set" | "event" => self.bump(),
            _ => {
                let found = self.found();
                self.recover(format!(
                    "expected `type`, `fn`, `let`, `set` or `event`, found {found}"
                ));
                self.finish();
                return;
            }
        }
        // The receiver and the name (`Player.tell`), or a name alone; an event may
        // be named in several words (`entity.motion.ended`).
        self.name();
        while self.at(".") {
            self.bump();
            self.name();
        }
        match kind.as_str() {
            "type" => {
                if self.eat(":") {
                    // `asset(item)`: one of the host's asset kinds.
                    self.name();
                    if self.eat("(") {
                        self.name();
                        self.expect(")");
                    }
                }
            }
            "let" | "set" => {
                if self.expect(":") {
                    self.type_ref();
                }
                // `needs "entity.movement"`: the node a set needs [FL C09], as a
                // host function's.
                while self.at("needs") {
                    self.start(K::NeedsClause);
                    self.bump();
                    if self.at_kind(K::Str) {
                        self.start(K::Literal);
                        self.bump();
                        self.finish();
                    } else {
                        let found = self.found();
                        self.error_here(format!(
                            "expected the permission node as a string, found {found}"
                        ));
                    }
                    self.finish();
                }
            }
            _ => {
                if self.at("(") {
                    self.param_list(false);
                }
                if self.at("->") {
                    self.start(K::RetType);
                    self.bump();
                    self.type_ref();
                    self.finish();
                }
                // `fails BagFull`: what a host function fails with [A1].
                if self.at("fails") {
                    self.start(K::FailsClause);
                    self.bump();
                    self.type_ref();
                    self.finish();
                }
                // `needs "item.give"`, `needs "entity.others" when owner`: the
                // permission node the call needs [FL C09]; one clause for each
                // (`needs "entity.spawn" needs "entity.others" when owner`).
                while self.at("needs") {
                    self.start(K::NeedsClause);
                    self.bump();
                    if self.at_kind(K::Str) {
                        self.start(K::Literal);
                        self.bump();
                        self.finish();
                    } else {
                        let found = self.found();
                        self.error_here(format!(
                            "expected the permission node as a string, found {found}"
                        ));
                    }
                    if self.eat("when") {
                        self.name();
                    }
                    self.finish();
                }
            }
        }
        if self.eat("=") {
            if self.at_kind(K::Str) {
                self.start(K::Literal);
                self.bump();
                self.finish();
            } else {
                let found = self.found();
                self.error_here(format!(
                    "expected the host target as a string, found {found}"
                ));
            }
        }
        self.end_of_statement();
        self.finish();
    }

    /// `var name: Type = value`, after `pub` and `modifiers` modifiers
    /// (`sync(owner) var`), then the host's clauses and `was`.
    fn var_member(&mut self, modifiers: usize) {
        self.start(K::VarMember);
        self.eat("pub");
        self.modifiers(modifiers);
        self.bump();
        self.declared_name();
        if self.eat(":") {
            self.type_ref();
        }
        if self.eat("=") {
            self.expr();
        }
        // The host's clauses (`merge .mean`) and `was old` [O5], in any order.
        loop {
            if self.at("was") {
                self.start(K::WasClause);
                self.bump();
                self.name();
                while self.eat(",") {
                    self.name();
                }
                self.finish();
            } else if self
                .peek()
                .is_some_and(|t| t.kind == K::Ident && !is_reserved(&t.text))
                && self.peek_nth(1).is_some_and(|t| t.text == ".")
            {
                self.start(K::VarClause);
                self.bump();
                self.bump();
                self.name();
                self.finish();
            } else {
                break;
            }
        }
        self.end_of_statement();
        self.finish();
    }

    /// `upgrade(old) { … }` [O5].
    fn upgrade_member(&mut self) {
        self.start(K::UpgradeMember);
        self.bump();
        if self.expect("(") {
            self.declared_name();
            self.expect(")");
        }
        if self.at("{") {
            self.block();
        } else {
            let found = self.found();
            self.recover(format!("expected `{{` to start the upgrade, found {found}"));
        }
        self.finish();
    }

    fn setting(&mut self) {
        self.start(K::SettingMember);
        self.eat("pub");
        // `internal let` at the top of a file, which the checker refuses (P0419).
        if self.at("internal") && self.peek_nth(1).is_some_and(|t| t.text == "let") {
            self.bump();
        }
        self.bump();
        self.declared_name();
        if self.eat(":") {
            self.type_ref();
        }
        if self.eat("=") {
            self.expr();
        }
        // `was range`: its old names, newest first, as a var's [A1; the owner's
        // decision, 2026-12-05].
        if self.at("was") {
            self.start(K::WasClause);
            self.bump();
            self.name();
            while self.eat(",") {
                self.name();
            }
            self.finish();
        }
        self.end_of_statement();
        self.finish();
    }

    /// `on event(…) { … }` after `modifiers` modifiers (`predicted on`).
    fn handler(&mut self, modifiers: usize) {
        self.start(K::Handler);
        self.modifiers(modifiers);
        self.bump();
        // `on every 0.5s`, `on every 1 / fire_rate`: a timer, and how often [T5]. On a
        // block also `on every ~8min` (the same small chance every tick, averaging
        // that), `on every 20t, chance: 0.05` and `on every 6min..10min` [B4].
        if self.at("every") && self.peek_nth(1).is_none_or(|t| t.text != ".") {
            self.start(K::EventRef);
            self.bump();
            self.finish();
            self.eat("~");
            if self.at("{") {
                self.error_here("expected how often after `every`, such as `0.5s`");
            } else {
                self.expr();
            }
            // The host's options on the timer: `, chance: 0.05` [B4].
            while self.at(",") && self.peek_nth(1).is_some_and(|t| t.kind == K::Ident) {
                self.start(K::TriggerOption);
                self.bump();
                self.bump();
                if self.expect(":") {
                    self.expr();
                }
                self.finish();
            }
            if self.at("{") {
                self.block();
            } else {
                let found = self.found();
                self.recover(format!("expected `{{` to start the handler, found {found}"));
            }
            self.finish();
            return;
        }
        // `on request sell(player: Player, …)`: a trigger of one of the host's
        // families, by its name [A7]. `every` above is the core's.
        if self.at_kind(K::Ident) && self.peek_nth(1).is_some_and(|t| t.kind == K::Ident) {
            self.start(K::TriggerFamily);
            self.bump();
            self.name();
            self.finish();
            if self.at("(") {
                self.param_list(false);
            }
            if self.at("{") {
                self.block();
            } else {
                let found = self.found();
                self.recover(format!("expected `{{` to start the handler, found {found}"));
            }
            self.finish();
            return;
        }
        self.start(K::EventRef);
        if self.at_kind(K::Ident) {
            self.bump();
            while self.at(".") {
                self.bump();
                if self.at_kind(K::Ident) {
                    self.bump();
                } else {
                    self.error_here("expected an event name after `.`");
                    break;
                }
            }
        } else {
            let found = self.found();
            self.error_here(format!("expected an event name, found {found}"));
        }
        self.finish();
        if self.at("(") {
            self.param_list(false);
        }
        if self.at("{") {
            self.block();
        } else {
            let found = self.found();
            self.recover(format!("expected `{{` to start the handler, found {found}"));
        }
        self.finish();
    }

    /// `(name: Type, …)`. In an enum case's (`case_fields`), a word before a name
    /// is a modifier (`picked_up(kind: Item, sum amount: int)` [rung 13, E4]);
    /// anywhere else it is the label callers write (`for length: time` [C12]).
    fn param_list(&mut self, case_fields: bool) {
        self.start(K::ParamList);
        self.open();
        while !self.at(")") && !self.at_eof() && !self.at_newline() {
            // A handler's argument may be a value: `on press(@game:cast)` [P1]. A
            // string there is read as one too, so the checker can offer its key
            // (P0508) rather than the parser stopping at it.
            if self.at_kind(K::Asset) || self.at_kind(K::Str) {
                self.start(K::Arg);
                self.expr();
                self.finish();
                if !self.eat(",") {
                    break;
                }
                continue;
            }
            self.start(K::Param);
            // A word before a name and its `:`; `sum: int` is a value called `sum`.
            if case_fields
                && self.at_kind(K::Ident)
                && self.peek_nth(1).is_some_and(|t| t.kind == K::Ident)
                && self.peek_nth(2).is_some_and(|t| t.text == ":")
            {
                self.modifier();
            }
            self.name();
            // `for length: time`: the label callers write, then the name the body
            // reads, for a label no body can read (`for` is a keyword) [C12].
            if self.at_kind(K::Ident) && self.peek_nth(1).is_some_and(|t| t.text == ":") {
                self.name();
            }
            if self.eat(":") {
                // `stack: look ItemStack`: the host function only reads it, so the
                // caller keeps it [A6]. A prelude's word; the checker says so
                // anywhere else.
                if self.at("look") && self.peek_nth(1).is_some_and(|t| t.kind == K::Ident) {
                    self.bump();
                }
                // `values: ..int`: any number of them, given bare [C12].
                self.eat("..");
                self.type_ref();
            } else if self.at_kind(K::Ident) {
                // `by Player`: a name, then what can only be its type. Say what is
                // missing and read on as if it were there.
                let found = self.found();
                self.error_here(format!(
                    "expected `:` between a parameter's name and its type, found {found}"
                ));
                self.type_ref();
            }
            // A default, for a labelled parameter that may be left out.
            if self.eat("=") {
                self.expr();
            }
            self.finish();
            if !self.eat(",") {
                break;
            }
        }
        self.close(")", "`,` or `)`");
        self.finish();
    }

    /// `Type`, `Type?`, `Type with A, B`, `Type with A, B?`: the `?` is the last thing
    /// in a type [grammar, Types]. Also `[Type]`, a list of them [T3], `[Key: Value]`,
    /// a map [A5], and `mod.Type`, a dependency's type by its mod [X1].
    fn type_ref(&mut self) {
        self.type_ref_within(0);
    }

    /// A type that is `lists` lists deep already: `[[[int]]]` is three.
    fn type_ref_within(&mut self, lists: usize) {
        self.start(K::TypeRef);
        // `ref Quest`: the id of a `Quest` record in the same data [Q6].
        if self.at("ref") && self.peek_nth(1).is_some_and(|t| t.kind == K::Ident) {
            self.start(K::RefMark);
            self.bump();
            self.finish();
        }
        let number = |t: &SyntaxToken| matches!(t.kind, K::Int | K::Float | K::Quantity);
        let range = self.peek().is_some_and(number)
            || (self.at("-") && self.peek_nth(1).is_some_and(number));
        if range {
            // `0.0..0.2`, `1..8`, `0..100 step 5`, `0deg..360deg step 15deg`: a range
            // as a setting's type, its ends and its notches [E6]. Each end binds
            // tighter than `..`, so `1..n + 2` ends at `n + 2`.
            self.start(K::RangeType);
            self.expr_bp(5);
            if self.expect("..") {
                self.expr_bp(5);
            }
            if self.at("step") {
                self.start(K::StepClause);
                self.bump();
                self.expr_bp(5);
                self.finish();
            }
            self.finish();
        } else if self.at("[") {
            if lists >= MAX_LIST_TYPE_DEPTH {
                self.error_here(format!(
                    "a list type can nest {MAX_LIST_TYPE_DEPTH} lists deep, and this is one more"
                ));
                self.finish();
                return;
            }
            self.open();
            self.type_ref_within(lists + 1);
            // `[int: Listing]`: a map, its key's type and its value's [A5].
            if self.eat(":") {
                self.type_ref_within(lists + 1);
            }
            self.close("]", "`]`");
            self.eat("?");
        } else if self.at_kind(K::Ident) {
            // `beltworks.Conveyor`: the mod, then the type.
            let qualified = self
                .peek_nth(1)
                .is_some_and(|t| t.kind == K::Punct && t.text == ".")
                && self.peek_nth(2).is_some_and(|t| t.kind == K::Ident);
            if qualified {
                self.start(K::ModQualifier);
                self.bump();
                self.bump();
                self.finish();
            }
            self.bump();
            // `Entity? with Counter`: the `?` is one place too early. Say where it
            // goes and read the type it meant.
            let early = self.at("?") && self.peek_nth(1).is_some_and(|t| t.text == "with");
            if early {
                self.error_here("the `?` goes after the `with` list, as in `Entity with Counter?`");
                self.bump();
            }
            if self.at("with") {
                self.start(K::WithClause);
                self.bump();
                loop {
                    // `with beltworks.Conveyor`: the mod, then the unit [X1].
                    let qualified = self.at_kind(K::Ident)
                        && self
                            .peek_nth(1)
                            .is_some_and(|t| t.kind == K::Punct && t.text == ".")
                        && self.peek_nth(2).is_some_and(|t| t.kind == K::Ident);
                    if qualified {
                        self.start(K::ModQualifier);
                        self.bump();
                        self.bump();
                        self.finish();
                    }
                    self.name();
                    if !self.with_continues() {
                        break;
                    }
                    self.bump();
                }
                self.finish();
            }
            if !early {
                self.eat("?");
            }
        } else {
            let found = self.found();
            self.error_here(format!("expected a type, found {found}"));
        }
        self.finish();
    }

    /// Whether the `,` here goes on with a `with` list: another unit or trait
    /// follows it. What follows decides: a `with` item is a name alone, where the
    /// next parameter is `name:` or `label name:` (`target: Entity with Effects, for
    /// length: time`), and a trailing comma (`with A,)`) ends the list too [F16].
    fn with_continues(&mut self) -> bool {
        let is = |t: Option<&SyntaxToken>, text: &str| {
            t.is_some_and(|t| t.kind == K::Punct && t.text == text)
        };
        if !self.at(",") || self.peek_nth(1).is_none_or(|t| t.kind != K::Ident) {
            return false;
        }
        let param = is(self.peek_nth(2), ":")
            || (self.peek_nth(2).is_some_and(|t| t.kind == K::Ident) && is(self.peek_nth(3), ":"));
        !param
    }

    // ---- statements --------------------------------------------------------------------

    fn block(&mut self) {
        if !self.fits(1) {
            self.skip_block();
            return;
        }
        self.start(K::Block);
        let outer = self.enter_braces();
        self.bump();
        loop {
            self.skip_newlines();
            if self.at("}") || self.at_eof() {
                break;
            }
            self.statement();
        }
        self.expect("}");
        self.leave_braces(outer);
        self.finish();
    }

    fn statement(&mut self) {
        if self.other_languages_line() {
            return;
        }
        if self.at("let") || self.at("var") {
            self.start(K::LetStmt);
            self.bump();
            self.declared_name();
            if self.eat(":") {
                self.type_ref();
            }
            if self.expect("=") {
                self.expr();
            }
            self.end_of_statement();
            self.finish();
        } else if self.at("if") {
            self.if_stmt();
            self.end_of_statement();
        } else if self.at("emit") {
            self.start(K::EmitStmt);
            self.bump();
            self.name();
            if self.at("(") {
                self.arg_list();
            }
            self.end_of_statement();
            self.finish();
        } else if self.at("fail") {
            self.start(K::FailStmt);
            self.bump();
            self.expr();
            self.end_of_statement();
            self.finish();
        } else if self.at("while") {
            self.start(K::WhileStmt);
            self.bump();
            self.condition();
            self.block_or_error("after the condition");
            self.end_of_statement();
            self.finish();
        } else if self.at("break") || self.at("continue") {
            // `break`, `continue` [M8].
            let kind = if self.at("break") {
                K::BreakStmt
            } else {
                K::ContinueStmt
            };
            self.start(kind);
            self.bump();
            self.end_of_statement();
            self.finish();
        } else if self.at("for") {
            self.start(K::ForStmt);
            self.bump();
            self.declared_name();
            // `for id, listing in listings`: a map's key and its value [A5].
            if self.eat(",") {
                self.declared_name();
            } else if self.eat(":") {
                // `for foe: Entity with Effects in entities`: only the items that
                // match [M8].
                self.type_ref();
            }
            self.expect("in");
            self.loop_list();
            self.block_or_error("after the list");
            self.end_of_statement();
            self.finish();
        } else if self.at_context_block() {
            // `server { … }`: a block that runs in one of the host's contexts [P2].
            let word = self.peek().map(|t| t.text.clone()).unwrap_or_default();
            self.start(K::ContextBlock);
            self.bump();
            self.block_or_error(&format!("after `{word}`"));
            self.end_of_statement();
            self.finish();
        } else if self.at("defer") {
            self.start(K::DeferStmt);
            self.bump();
            self.block_or_error("after `defer`");
            self.end_of_statement();
            self.finish();
        } else if self.at("return") {
            self.start(K::ReturnStmt);
            self.bump();
            if !(self.at_newline() || self.at("}") || self.at(";") || self.at_eof()) {
                self.expr();
            }
            self.end_of_statement();
            self.finish();
        } else {
            let cp = self.checkpoint();
            if !self.expr() {
                // `expr` reported it; skip the rest of the line.
                self.skip_broken(true);
                return;
            }
            let op = self.peek().map(|t| t.text.clone()).unwrap_or_default();
            if ASSIGN_OPS.contains(&op.as_str()) && self.at_kind(K::Punct) {
                self.builder.start_at(cp, K::AssignStmt);
                self.bump();
                self.expr();
                self.end_of_statement();
                self.finish();
            } else {
                self.builder.start_at(cp, K::ExprStmt);
                self.end_of_statement();
                self.finish();
            }
        }
    }

    /// Take a `{ … }` that is nested too deeply as tokens, up to the `}` that closes
    /// it, without reading it.
    fn skip_block(&mut self) {
        self.start(K::Error);
        let mut open = 0usize;
        while let Some(t) = self.peek() {
            if t.kind == K::Punct {
                match t.text.as_str() {
                    "{" => open += 1,
                    "}" => open -= 1,
                    _ => {}
                }
            }
            self.bump();
            if open == 0 {
                break;
            }
        }
        self.finish();
    }

    fn block_or_error(&mut self, after: &str) {
        if self.at("{") {
            self.block();
        } else {
            self.missing_braces(after);
        }
    }

    /// Code that isn't in braces (`if (a) print("x")`), where a block is wanted.
    fn missing_braces(&mut self, after: &str) {
        let said = self.errors.len();
        let found = self.found();
        self.error_here(format!("expected `{{` {after}, found {found}"));
        if let Some(e) = self.errors.get_mut(said) {
            let help = "code goes in braces, one line of it too: `if a { … }`";
            e.help.get_or_insert_with(|| help.to_string());
        }
    }

    fn if_stmt(&mut self) {
        self.start(K::IfStmt);
        self.bump();
        if self.at("let") {
            // `if let name = value`: runs when the value isn't `none` [F1]; a type
            // after the name narrows it (`if let t: Entity with Effects = …`) [F2].
            self.start(K::IfLet);
            self.bump();
            self.declared_name();
            if self.eat(":") {
                self.type_ref();
            }
            self.expect("=");
            self.expr();
            self.finish();
        } else if self.at("mod")
            && self.peek_nth(1).is_some_and(|t| t.kind == K::Ident)
            && self.peek_nth(2).is_some_and(|t| t.text == "{")
        {
            // `if mod beltworks { … }`: runs when the optional dependency is loaded
            // [X5; crossmod-1 O]. `mod` is no keyword: anywhere else it is a name.
            self.start(K::IfMod);
            self.bump();
            self.bump();
            self.finish();
        } else {
            self.condition();
        }
        if self.at("{") {
            self.block();
        } else {
            self.missing_braces("after the condition");
        }
        if self.at("else") && !self.fits(1) {
            self.skip_broken(true);
        } else if self.at("else") {
            self.start(K::ElseBranch);
            self.bump();
            if self.at("if") {
                self.if_stmt();
            } else if self.at("{") {
                self.block();
            } else {
                let found = self.found();
                self.error_here(format!("expected `{{` or `if` after `else`, found {found}"));
            }
            self.finish();
        }
        self.finish();
    }

    /// `if c { a } else { b }` as a value: each branch gives its last expression.
    fn if_expr(&mut self) {
        self.start(K::IfExpr);
        self.bump();
        self.condition();
        if self.at("{") {
            self.block();
        } else {
            self.missing_braces("after the condition");
        }
        if self.at("else") && !self.fits(1) {
            self.skip_broken(true);
        } else if self.at("else") {
            self.start(K::ElseBranch);
            self.bump();
            if self.at("if") {
                self.if_expr();
            } else if self.at("{") {
                self.block();
            } else {
                let found = self.found();
                self.error_here(format!("expected `{{` or `if` after `else`, found {found}"));
            }
            self.finish();
        }
        self.finish();
    }

    // ---- expressions -------------------------------------------------------------------

    /// Parse an expression; false (with an error) when none starts here.
    fn expr(&mut self) -> bool {
        if !self.arm_head && self.at_closure() {
            return self.closure();
        }
        // Whatever is nested in this expression is not an arm's head any more.
        let arm_head = std::mem::replace(&mut self.arm_head, false);
        let ok = self.expr_bp(0);
        self.arm_head = arm_head;
        ok
    }

    /// Whether a closure starts here: `name =>`, or `(a, b) =>` [T2].
    fn at_closure(&mut self) -> bool {
        let Some(t) = self.peek() else {
            return false;
        };
        if t.kind == K::Ident && !is_reserved(&t.text) {
            return self.peek_nth(1).is_some_and(|t| t.text == "=>");
        }
        if t.text != "(" {
            return false;
        }
        // `(`, names with commas between, `)`, then `=>`.
        let mut n = 1;
        loop {
            if !self
                .peek_nth(n)
                .is_some_and(|t| t.kind == K::Ident && !is_reserved(&t.text))
            {
                return false;
            }
            match self.peek_nth(n + 1).map(|t| t.text.clone()).as_deref() {
                Some(",") => n += 2,
                Some(")") => return self.peek_nth(n + 2).is_some_and(|t| t.text == "=>"),
                _ => return false,
            }
        }
    }

    /// `foe => foe.Health.current`, `(a, b) => a + b`: the parameters, then what it
    /// gives. It binds loosest of all, so its value runs to the end of the argument.
    fn closure(&mut self) -> bool {
        if !self.fits(1) {
            self.skip_broken(true);
            return true;
        }
        self.start(K::ClosureExpr);
        if self.at("(") {
            self.bump();
            while !self.at(")") {
                self.start(K::Param);
                self.bump();
                self.finish();
                self.eat(",");
            }
            self.bump();
        } else {
            self.start(K::Param);
            self.bump();
            self.finish();
        }
        self.bump();
        let ok = self.expr();
        self.finish();
        // `x => hits = x`: a closure is one expression, which works a value out; an
        // assignment is a statement, and changes what is outside it.
        if ok
            && let Some(t) = self.peek()
            && matches!(t.text.as_str(), "=" | "+=" | "-=" | "*=" | "/=")
        {
            let at = t.range;
            self.error_coded_at(
                NOT_PATINA,
                at,
                "a closure works out a value and changes nothing: an assignment can't stand in one"
                    .to_string(),
            );
        }
        ok
    }

    fn expr_bp(&mut self, min: u8) -> bool {
        let cp = self.checkpoint();
        if !self.prefix() {
            return false;
        }
        while let Some(t) = self.peek() {
            if !matches!(t.kind, K::Punct | K::Ident) {
                break;
            }
            let text = t.text.clone();
            let word = t.kind == K::Ident;
            let Some(power) = binary_power(&text) else {
                break;
            };
            if power <= min {
                break;
            }
            // The operator wraps what is to its left, one level further down.
            if !self.fits(1 + self.builder.height_since(cp)) {
                self.skip_broken(true);
                break;
            }
            self.builder.start_at(cp, K::BinaryExpr);
            let or_else = text == "??";
            self.bump();
            if word {
                self.continue_line();
            }
            // `?? return`, `?? fail .reason`, `?? continue` and `?? break` stand where
            // a value would [A1, grammar "Expressions"].
            if or_else && self.at_exit() {
                self.exit_expr();
                self.finish();
                continue;
            }
            if !self.expr_bp(power) {
                self.finish();
                return true;
            }
            self.finish();
            // Comparisons do not chain [grammar, level 5].
            if power == 4
                && let Some(next) = self.peek()
                && binary_power(&next.text) == Some(4)
                && (next.kind == K::Punct || next.text == "in")
            {
                self.error_here("comparisons don't chain: use `&&` between them");
            }
        }
        true
    }

    /// Whether a way out starts here: `return`, `fail`, `continue` or `break`.
    fn at_exit(&mut self) -> bool {
        self.at("return") || self.at("fail") || self.at("continue") || self.at("break")
    }

    /// `return`, `fail .x`, `continue` or `break` after `??` or `=>`: a statement
    /// node inside the expression.
    fn exit_expr(&mut self) {
        if self.at("return") {
            self.start(K::ReturnStmt);
            self.bump();
            // A bare `return` ends where the value it stands in does: at a line's end,
            // a `,`, or the bracket around it (`f(x ?? return)`, `[a ?? return]`).
            if !(self.at_newline()
                || self.at("}")
                || self.at(";")
                || self.at_eof()
                || self.at(",")
                || self.at(")")
                || self.at("]"))
            {
                self.expr();
            }
            self.finish();
        } else if self.at("continue") || self.at("break") {
            let kind = if self.at("break") {
                K::BreakStmt
            } else {
                K::ContinueStmt
            };
            self.start(kind);
            self.bump();
            self.finish();
        } else {
            self.start(K::FailStmt);
            self.bump();
            self.expr();
            self.finish();
        }
    }

    fn prefix(&mut self) -> bool {
        if !self.fits(1) {
            self.skip_broken(true);
            return true;
        }
        if self.at("try") {
            self.start(K::TryExpr);
            self.bump();
            let ok = self.prefix();
            self.finish();
            return ok;
        }
        // `start f()`. Before a word that is an operator (`start div 2`), `start` is a
        // name like any other.
        if self.at("start")
            && self
                .peek_nth(1)
                .is_some_and(|t| t.kind == K::Ident && binary_power(&t.text).is_none())
        {
            self.start(K::StartExpr);
            self.bump();
            let ok = self.postfix();
            self.finish();
            return ok;
        }
        if self.at("wait") {
            self.wait_expr();
            return true;
        }
        if self.at("!") || self.at("-") {
            self.start(K::PrefixExpr);
            self.bump();
            let ok = self.prefix();
            self.finish();
            return ok;
        }
        self.not_word();
        self.postfix()
    }

    /// `wait 7s`, `wait until c`, `wait first { arm … }`, each with an optional
    /// `, at_most: t` [M2, T6, O4]. A `??` after any of them is what the wait gives:
    /// `wait arrow.landed ?? return`, `wait x, at_most: 5s ?? return` (its operands
    /// stop before `??`; `wait (a ?? b)` writes the other).
    fn wait_expr(&mut self) {
        self.start(K::WaitExpr);
        self.bump();
        if self.at("until") {
            self.bump();
            self.expr_bp(1);
        } else if self.at("first") && self.peek_nth(1).is_some_and(|t| t.text == "{") {
            self.bump();
            let outer = self.enter_braces();
            self.bump();
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                self.start(K::RaceArm);
                self.eat("until");
                self.arm_head = true;
                self.expr();
                self.arm_head = false;
                if self.expect("=>") {
                    if self.at("{") {
                        self.block();
                    } else {
                        self.expr();
                    }
                }
                self.finish();
                if !self.eat(",") && !self.at_newline() && !self.at("}") {
                    let found = self.found();
                    self.recover(format!("expected the end of the arm, found {found}"));
                }
            }
            self.expect("}");
            self.leave_braces(outer);
        } else {
            self.expr_bp(1);
        }
        if self.at(",") && self.peek_nth(1).is_some_and(|t| t.text == "at_most") {
            self.bump();
            self.start(K::Label);
            self.bump();
            self.expect(":");
            self.finish();
            self.expr_bp(1);
        }
        self.finish();
    }

    fn postfix(&mut self) -> bool {
        if !self.fits(1) {
            self.skip_broken(true);
            return true;
        }
        let cp = self.checkpoint();
        if !self.primary() {
            return false;
        }
        loop {
            // Each `.x`, `?.x` and `(…)` wraps what is to its left.
            if (self.at("?.") || self.at(".") || self.at("("))
                && !self.fits(1 + self.builder.height_since(cp))
            {
                self.skip_broken(true);
                break;
            }
            if self.at("?.") {
                self.builder.start_at(cp, K::OptFieldExpr);
                self.bump();
                if self.at_kind(K::Ident) {
                    self.start(K::NameRef);
                    self.bump();
                    self.finish();
                } else {
                    self.error_here("expected a name after `?.`");
                }
                self.finish();
            } else if self.at(".") {
                self.builder.start_at(cp, K::FieldExpr);
                self.bump();
                if self.at_kind(K::Ident) {
                    self.start(K::NameRef);
                    self.bump();
                    self.finish();
                    // `entity.Freezable?`: the thing of that kind on the entity, or
                    // none [C2, X3; crossmod-1 T, the engine's E6]. Glued to the name.
                    if self.at("?") && self.glued() {
                        self.bump();
                    }
                } else {
                    self.error_here("expected a name after `.`");
                }
                self.finish();
            } else if self.at("(") {
                self.builder.start_at(cp, K::CallExpr);
                self.arg_list();
                self.finish();
            } else if self.at("[") && self.glued() {
                // `listings[id]`, `scores[team, or: 0]` [A5, T3]. A `[` after a space or
                // on a new line starts a list of its own. Whether what is indexed can
                // be is the checker's to say.
                if !self.fits(1 + self.builder.height_since(cp)) {
                    self.skip_broken(true);
                    break;
                }
                self.builder.start_at(cp, K::IndexExpr);
                self.index_args();
                self.finish();
            } else {
                break;
            }
        }
        true
    }

    fn primary(&mut self) -> bool {
        let Some(t) = self.peek() else {
            let found = self.found();
            self.error_here(format!("expected an expression, found {found}"));
            return false;
        };
        match t.kind {
            // Text that never closed: it stands where a value does, and taking it
            // reports why it never closed. It is not a literal for anyone after the
            // parser, so it sits in an error node.
            K::ErrorToken if t.is_unclosed_text() => {
                self.start(K::Error);
                self.bump();
                self.finish();
                true
            }
            // Text with `{…}` in it: a node of its pieces, the code in the tree [FL C33].
            K::Str if interpolates(&t.text) => {
                if self.too_deep {
                    self.start(K::Literal);
                    self.bump();
                    self.finish();
                } else {
                    self.text_literal();
                }
                true
            }
            // `20:00`: a time of day [A8].
            K::Int | K::Float | K::Str | K::Quantity | K::Asset | K::Clock => {
                self.start(K::Literal);
                self.bump();
                self.finish();
                true
            }
            K::Ident if t.text == "true" || t.text == "false" => {
                self.start(K::Literal);
                self.bump();
                self.finish();
                true
            }
            K::Ident if !is_reserved(&t.text) => {
                self.start(K::NameRef);
                self.bump();
                self.finish();
                true
            }
            K::Ident if t.text == "if" => {
                self.if_expr();
                true
            }
            K::Ident if t.text == "match" => {
                self.match_expr();
                true
            }
            K::Punct if t.text == "." => {
                self.start(K::DotCase);
                self.bump();
                if self.at_kind(K::Ident) {
                    self.start(K::NameRef);
                    self.bump();
                    self.finish();
                } else {
                    self.error_here("expected a case name after `.`");
                }
                self.finish();
                true
            }
            K::Punct if t.text == "[" => {
                // `[3, 2, 1]` is a list; `[:]` and `[1: a, 2: b]` are maps [A5]: a `:`
                // in the first item, outside any bracket, says which.
                let map = self.map_ahead();
                self.start(if map { K::MapExpr } else { K::ListExpr });
                self.open();
                if map && self.at(":") {
                    self.bump();
                    self.close("]", "`]`");
                    self.finish();
                    return true;
                }
                while !self.at("]") && !self.at_eof() && !self.at_newline() {
                    if !self.expr() {
                        break;
                    }
                    if map && !(self.expect(":") && self.expr()) {
                        break;
                    }
                    if !self.eat(",") {
                        break;
                    }
                }
                self.close("]", "`,` or `]`");
                self.finish();
                true
            }
            K::Punct if t.text == "(" => {
                self.start(K::ParenExpr);
                self.open();
                self.expr();
                self.close(")", "`)`");
                self.finish();
                true
            }
            // `30x`: a number glued to a word that is no unit (P0902, independent
            // audit, 2026-12-05, finding 12). A hexadecimal number or an exponent
            // (`0xFF`, `1e5`) is no unit: there are none, and it is P0101.
            K::ErrorToken if glued_unit(&t.text).is_some() => {
                let unit = glued_unit(&t.text).unwrap_or_default();
                let message = format!(
                    "`{}`: `{unit}` isn't a unit this compiler knows: times are `ms`, `s`, `min`, `h` and `d`, turns `deg`, `rad` and `turn`, lengths `m` and `cm`",
                    t.text
                );
                self.error_coded(UNKNOWN_UNIT, message);
                false
            }
            _ => {
                // `5%`: a number and `%` with nothing after it, which reads as a
                // unit and is none (P0902).
                if let Some((n, pct)) = self.last_two()
                    && pct.text == "%"
                    && matches!(n.kind, K::Int | K::Float)
                    && n.range.end == pct.range.start
                {
                    let message = format!(
                        "`{}%` isn't a quantity: `%` is the remainder of a division, and no unit; write a fraction (`0.05`)",
                        n.text
                    );
                    let at = pct.range;
                    self.error_coded_at(UNKNOWN_UNIT, at, message);
                    return false;
                }
                // `x++`: an operator twice, which reads as `+` with nothing after it.
                // The language has no `++` or `--`: a var steps with `+= 1`.
                if let Some((_, op)) = self.last_two()
                    && let Some(t) = self.tokens.get(self.pos).cloned()
                    && (op.text == "+" || op.text == "-")
                    && t.text == op.text
                    && op.range.end == t.range.start
                {
                    let message = format!(
                        "there is no `{0}{0}` in Patina: write `{0}= 1` to step a var",
                        op.text
                    );
                    let at = TextRange::new(op.range.start, t.range.end);
                    self.error_coded_at(NOT_PATINA, at, message);
                    // The second sign is taken, in an error node, so the line has
                    // one mistake.
                    self.start(K::Error);
                    self.bump();
                    self.finish();
                    return true;
                }
                let found = self.found();
                self.error_here(format!("expected an expression, found {found}"));
                false
            }
        }
    }

    /// The last two tokens taken that aren't trivia, in order.
    fn last_two(&self) -> Option<(SyntaxToken, SyntaxToken)> {
        let mut it = self.tokens[..self.emitted]
            .iter()
            .rev()
            .filter(|t| !t.kind.is_trivia() && t.kind != K::Newline);
        let b = it.next()?.clone();
        let a = it.next()?.clone();
        Some((a, b))
    }

    /// `match x { pattern => value … }`; an arm's value is an expression or a block.
    fn match_expr(&mut self) {
        self.start(K::MatchExpr);
        self.bump();
        self.expr();
        if self.expect("{") {
            let outer = self.enter_braces();
            loop {
                self.skip_newlines();
                if self.at("}") || self.at_eof() {
                    break;
                }
                self.start(K::MatchArm);
                self.pattern();
                if self.at("where") {
                    self.start(K::Guard);
                    self.bump();
                    // `where ready =>`: the `=>` is the arm's, not a closure's.
                    self.arm_head = true;
                    self.expr();
                    self.arm_head = false;
                    self.finish();
                }
                if self.expect("=>") {
                    if self.at("{") {
                        self.block();
                    } else if self.at_exit() {
                        self.exit_expr();
                    } else {
                        self.expr();
                    }
                }
                self.finish();
                if !self.eat(",") && !self.at_newline() && !self.at("}") {
                    let found = self.found();
                    self.recover(format!("expected the end of the arm, found {found}"));
                }
            }
            self.expect("}");
            self.leave_braces(outer);
        }
        self.finish();
    }

    /// The values of a case in a pattern, in order, each a pattern of its own: a name
    /// the arm gives it (`(need)`), `_` to skip it, a literal or a case it must be
    /// (`(kind, count: 1)`, `(.fast, _)`). A label may say which value it is [A3].
    fn case_values(&mut self) {
        self.open();
        while !self.at(")") && !self.at_eof() && !self.at_newline() {
            self.start(K::CaseValue);
            let labelled = self.at_kind(K::Ident)
                && self
                    .peek_nth(1)
                    .is_some_and(|t| t.kind == K::Punct && t.text == ":");
            if labelled {
                self.start(K::Label);
                self.bump();
                self.bump();
                self.finish();
            }
            let read = self.pattern_within(true);
            self.finish();
            if !read || !self.eat(",") {
                break;
            }
        }
        self.close(")", "`,` or `)`");
    }

    /// A pattern: `.case`, `.case(value, _, label: value)`, `none`, `else`, `_`,
    /// `name: Type`, a type alone (`Entity with Effects`), or a literal (`3`, `-1`,
    /// `"north"`).
    fn pattern(&mut self) {
        self.pattern_within(false);
    }

    /// A pattern, `nested` inside a case's values: there a name is one the arm gives
    /// the value (a keyword can't be one), where at the top a word alone is a type or
    /// a name, as the checker finds it. False when nothing could be read.
    fn pattern_within(&mut self, nested: bool) -> bool {
        // A pattern and the case value it is in are two levels, and its case's
        // values one more.
        if !self.fits(3) {
            self.skip_broken(true);
            return false;
        }
        self.start(K::Pattern);
        let mut read = true;
        let next_is = |p: &mut Self, n: usize, text: &str| {
            p.peek_nth(n)
                .is_some_and(|t| t.kind != K::Str && t.text == text)
        };
        if self.at(".") {
            self.bump();
            if self.at_kind(K::Ident) {
                self.start(K::Name);
                self.bump();
                self.finish();
                if self.at("(") {
                    self.case_values();
                }
            } else {
                self.error_here("expected a case name after `.`");
            }
        } else if !nested && self.at_kind(K::Ident) && next_is(self, 1, ":") {
            self.declared_name();
            self.bump();
            self.type_ref();
        } else if self.at_kind(K::Ident) && next_is(self, 1, "with") {
            // `Entity with Effects`: a type and the units it carries [F2].
            self.type_ref();
        } else if self.at("-")
            && self
                .peek_nth(1)
                .is_some_and(|t| matches!(t.kind, K::Int | K::Float))
        {
            // A number below zero.
            self.bump();
            self.bump();
        } else if self.at_kind(K::Int) || self.at_kind(K::Str) || self.at_kind(K::Float) {
            self.bump();
        } else if nested && self.at("_") {
            self.name();
        } else if nested
            && self.at_kind(K::Ident)
            && !matches!(
                self.peek().map(|t| t.text.as_str()),
                Some("true" | "false" | "none")
            )
            && !self
                .peek()
                .is_some_and(|t| t.text.starts_with(|c: char| c.is_ascii_uppercase()))
        {
            // A name the arm gives this value.
            read = self.declared_name();
        } else if self.at_kind(K::Ident) {
            self.bump();
        } else {
            let found = self.found();
            if nested {
                self.error_here(format!(
                    "expected a name for this value, `_` to skip it, or what it must be, found {found}"
                ));
            } else {
                self.error_here(format!("expected a pattern, found {found}"));
            }
            read = false;
        }
        self.finish();
        read
    }

    /// Whether the `[` here opens a map: `[:]`, or a first item followed by a `:`
    /// before any `,` or `]` outside brackets of its own.
    ///
    /// One pass over the tokens after the `[`, never past code nested deeper than
    /// [`MAX_NESTING`]: a run of thousands of `[` costs each one a bounded look.
    fn map_ahead(&mut self) -> bool {
        self.skip_trivia();
        let mut depth = 0usize;
        let after = self.tokens.iter().skip(self.pos + 1);
        for t in after.filter(|t| !t.kind.is_trivia()) {
            match (t.kind, t.text.as_str()) {
                (K::Newline, _) => return false,
                (K::Punct, "(" | "[" | "{") => {
                    depth += 1;
                    if depth > MAX_NESTING {
                        return false;
                    }
                }
                (K::Punct, ")" | "}") => depth = depth.saturating_sub(1),
                (K::Punct, "]") if depth == 0 => return false,
                (K::Punct, "]") => depth -= 1,
                (K::Punct, ",") if depth == 0 => return false,
                (K::Punct, ":") if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    /// `[key]` or `[key, or: default]` after a value: arguments in square brackets.
    fn index_args(&mut self) {
        self.start(K::ArgList);
        self.open();
        while !self.at("]") && !self.at_eof() {
            self.start(K::Arg);
            let labelled = self.peek().is_some_and(|t| t.kind == K::Ident)
                && self
                    .peek_nth(1)
                    .is_some_and(|t| t.kind == K::Punct && t.text == ":");
            if labelled {
                self.start(K::Label);
                self.bump();
                self.bump();
                self.finish();
            }
            self.expr();
            self.finish();
            if !self.eat(",") {
                break;
            }
        }
        self.close("]", "`,` or `]`");
        self.finish();
    }

    fn arg_list(&mut self) {
        self.start(K::ArgList);
        self.open();
        while !self.at(")") && !self.at_eof() {
            self.start(K::Arg);
            let labelled = self.peek().is_some_and(|t| t.kind == K::Ident)
                && self
                    .peek_nth(1)
                    .is_some_and(|t| t.kind == K::Punct && t.text == ":");
            if labelled {
                self.start(K::Label);
                self.bump();
                self.bump();
                self.finish();
            }
            self.expr();
            self.finish();
            if !self.eat(",") {
                break;
            }
        }
        self.close(")", "`,` or `)`");
        self.finish();
    }
}

/// How deep a list type may nest: `[[[[int]]]]` is four. The parser reads a type by
/// calling itself, so there must be a bound; nothing in the corpus nests two.
const MAX_LIST_TYPE_DEPTH: usize = 4;

/// Words that never stand alone as a value: the core language's keywords
/// ([`crate::words::KEYWORDS`]). A host's words are no keywords here; its surface
/// profile reserves the ones it keeps.
pub fn is_reserved(word: &str) -> bool {
    crate::words::KEYWORDS.contains(&word)
}

#[cfg(test)]
#[path = "../tests/src/grammar_test.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/src/grammar_corpus_test.rs"]
mod corpus;

/// The word a number is glued to (`x` of `30x`), where it reads as a unit: not a
/// hexadecimal number's (`0xFF`, `0b1`, `0o7`) or an exponent's (`1e5`).
fn glued_unit(text: &str) -> Option<&str> {
    if !text.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '.');
    let mut chars = unit.chars();
    let first = chars.next()?;
    let second = chars.next();
    let numeric = matches!(first, 'e' | 'E')
        && second.is_some_and(|c| c.is_ascii_digit() || c == '+' || c == '-');
    let based = text.starts_with('0')
        && text.len() > 1
        && unit.len() == text.len() - 1
        && matches!(first, 'x' | 'X' | 'b' | 'B' | 'o' | 'O');
    (!numeric && !based).then_some(unit)
}

/// A string written as several (`"She says "hi""`) as one: the quotes inside it
/// escaped, those already escaped left as they are.
fn escape_inner_quotes(written: &str) -> String {
    let inner = &written[1..written.len() - 1];
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in inner.chars() {
        if c == '"' && backslashes % 2 == 0 {
            out.push('\\');
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        out.push(c);
    }
    out.push('"');
    out
}
