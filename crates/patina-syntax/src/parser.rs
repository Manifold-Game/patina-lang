//! A recognising parser for Patina, following docs/grammar.md.
//!
//! It checks that source fits the grammar and records which constructs it used
//! ("features"), which the corpus runner turns into the gap report. It builds no tree
//! yet: that comes with the checker.

use crate::lexer::{Kind, Token};
use crate::tree::{MAX_NESTING, MAX_TREE_DEPTH};

#[derive(Clone, Debug)]
pub struct ParseError {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// A whole `.pta` file.
    File,
    /// A snippet from a design decision: items, members, statements or expressions in any
    /// order, with `…` standing for something omitted.
    Fragment,
}

pub struct Parser<'t> {
    toks: &'t [Token],
    pos: usize,
    mode: Mode,
    /// Constructs seen, in order (`item.component`, `stmt.wait_first`…).
    pub features: Vec<&'static str>,
    /// The error that got furthest, for fragment backtracking.
    furthest: Option<ParseError>,
    /// How many of [`Parser::deeper`]'s levels are open: at most [`MAX_TREE_DEPTH`],
    /// so code nested past the limit is an error, not a stack overflow.
    depth: usize,
}

type R<T = ()> = Result<T, ParseError>;

const ITEM_WORDS: &[&str] = &[
    "component",
    "block",
    "item",
    "brush",
    "gizmo",
    "trait",
    "struct",
    "enum",
    "amount",
    "data",
    "extend",
    "fn",
    "import",
    "type",
];
/// Words that can never stand alone as a value.
const RESERVED: &[&str] = &[
    "component",
    "fn",
    "let",
    "var",
    "needs",
    "event",
    "emit",
    "else",
    "for",
    "while",
    "in",
    "on",
    "pub",
    "sync",
    "struct",
    "enum",
    "trait",
    "import",
    "defer",
    "predicted",
    "gizmo",
    "brush",
    "extend",
    "upgrade",
    "fails",
    "with",
    "where",
];
const PRIMS: &[&str] = &[
    "int",
    "float",
    "bool",
    "string",
    "text",
    "time",
    "angle",
    "distance",
    "speed",
    "acceleration",
    "spin",
    "rate",
];

fn is_type_name(t: &Token) -> bool {
    t.kind == Kind::Word
        && t.text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
}

impl<'t> Parser<'t> {
    pub fn new(toks: &'t [Token], mode: Mode) -> Self {
        Parser {
            toks,
            pos: 0,
            mode,
            features: Vec::new(),
            furthest: None,
            depth: 0,
        }
    }

    /// `f` one level deeper. Every cycle of this recursive descent passes through a
    /// level (an expression's `unary`, a `block`, a `ty`, a `pattern`), and each level
    /// is at least one level of the tree the tree parser builds, so the code it
    /// refuses as too deep is all this one refuses.
    fn deeper(&mut self, f: fn(&mut Self) -> R) -> R {
        if self.depth >= MAX_TREE_DEPTH {
            let t = self.peek().clone();
            let e = ParseError {
                line: t.line,
                col: t.col,
                message: format!(
                    "this is nested more than {MAX_NESTING} levels deep: split it up, for example with a `let`"
                ),
            };
            if self
                .furthest
                .as_ref()
                .is_none_or(|f| (e.line, e.col) > (f.line, f.col))
            {
                self.furthest = Some(e.clone());
            }
            return Err(e);
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    // ---- token helpers ----------------------------------------------------------------

    fn peek(&self) -> &Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }
    fn peek_at(&self, n: usize) -> &Token {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)]
    }
    fn at(&self, s: &str) -> bool {
        self.peek().is(s)
    }
    fn at_kind(&self, k: Kind) -> bool {
        self.peek().kind == k
    }
    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.at(s) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn err<T>(&mut self, what: &str) -> R<T> {
        let t = self.peek().clone();
        let e = ParseError {
            line: t.line,
            col: t.col,
            message: format!("expected {what}, found {t}"),
        };
        let further = match &self.furthest {
            None => true,
            Some(f) => (e.line, e.col) > (f.line, f.col),
        };
        if further {
            self.furthest = Some(e.clone());
        }
        Err(e)
    }
    fn expect(&mut self, s: &str) -> R {
        if self.eat(s) {
            Ok(())
        } else {
            self.err(&format!("`{s}`"))
        }
    }
    fn word(&mut self) -> R<Token> {
        if self.at_kind(Kind::Word) {
            Ok(self.bump())
        } else {
            self.err("a name")
        }
    }
    fn type_name(&mut self) -> R<Token> {
        if is_type_name(self.peek()) {
            Ok(self.bump())
        } else {
            self.err("a Capitalized type name")
        }
    }
    fn skip_newlines(&mut self) {
        while self.at_kind(Kind::Newline) || self.at(";") {
            self.bump();
        }
    }
    fn end_of_statement(&mut self) -> R {
        if self.at_kind(Kind::Newline) || self.at(";") {
            if self.at(";") {
                self.feature("semicolon");
            }
            self.bump();
            Ok(())
        } else if self.at("}") || self.at_kind(Kind::Eof) {
            Ok(())
        } else {
            self.err("the end of the line")
        }
    }
    fn feature(&mut self, f: &'static str) {
        self.features.push(f);
    }
    fn ellipsis(&mut self) -> bool {
        // `…` is only for fragments; in a file the caller's next expectation fails on it.
        if self.mode == Mode::Fragment && self.at_kind(Kind::Ellipsis) {
            self.bump();
            self.feature("fragment.ellipsis");
            true
        } else {
            false
        }
    }

    // ---- entry points -------------------------------------------------------------------

    pub fn parse(mut self) -> (R, Vec<&'static str>) {
        let r = match self.mode {
            Mode::File => self.file(),
            Mode::Fragment => self.fragment(),
        };
        (r, self.features)
    }

    fn file(&mut self) -> R {
        loop {
            self.skip_newlines();
            if self.at_kind(Kind::Eof) {
                return Ok(());
            }
            self.item()?;
        }
    }

    fn fragment(&mut self) -> R {
        loop {
            self.skip_newlines();
            if self.at_kind(Kind::Eof) {
                return Ok(());
            }
            if self.ellipsis() {
                continue;
            }
            let start = self.pos;
            let feats = self.features.len();
            self.furthest = None;
            let attempts: [fn(&mut Self) -> R; 3] =
                [Self::item_then_end, Self::member_then_end, Self::statement];
            let mut ok = false;
            for attempt in attempts {
                self.pos = start;
                self.features.truncate(feats);
                if attempt(self).is_ok() {
                    ok = true;
                    break;
                }
            }
            if !ok {
                let e = self.furthest.clone().unwrap_or(ParseError {
                    line: 0,
                    col: 0,
                    message: "unparseable".into(),
                });
                return Err(e);
            }
        }
    }

    fn item_then_end(&mut self) -> R {
        let save_mods = self.pos;
        self.modifiers();
        let w = self.peek().text.clone();
        if !ITEM_WORDS.contains(&w.as_str()) {
            self.pos = save_mods;
            return self.err("an item");
        }
        self.pos = save_mods;
        self.item()
    }
    fn member_then_end(&mut self) -> R {
        self.member()
    }

    // ---- items ---------------------------------------------------------------------------

    fn modifiers(&mut self) {
        loop {
            if self.at("pub") || self.at("unique") {
                self.bump();
            } else if self.at("client") && self.peek_at(1).is("component") {
                self.bump();
                self.feature("item.client_component");
            } else if self.at("deprecated") && self.peek_at(1).is("(") {
                self.bump();
                self.bump();
                if self.at_kind(Kind::Str) {
                    self.bump();
                }
                let _ = self.expect(")");
                self.feature("modifier.deprecated");
            } else if self.at("internal") && self.peek_at(1).is("fn") {
                // `internal fn`: its mod's components call it, no other mod.
                self.bump();
                self.feature("modifier.internal");
            } else {
                break;
            }
        }
    }

    fn item(&mut self) -> R {
        if self.at("import") {
            self.bump();
            self.feature("item.import");
            self.word()?;
            self.expect(".")?;
            self.word()?;
            if self.eat("as") {
                self.word()?;
            }
            return self.end_of_statement();
        }
        self.modifiers();
        let w = self.peek().text.clone();
        match w.as_str() {
            "component" | "block" | "item" | "brush" => {
                self.bump();
                self.feature(match w.as_str() {
                    "component" => "item.component",
                    "block" => "item.block",
                    "item" => "item.item",
                    _ => "item.brush",
                });
                self.type_name()?;
                self.traits()?;
                self.members_block()
            }
            "gizmo" => {
                self.bump();
                self.feature("item.gizmo");
                self.expect("for")?;
                self.type_name()?;
                self.members_block()
            }
            "trait" => {
                self.bump();
                self.feature("item.trait");
                self.type_name()?;
                self.expect("{")?;
                loop {
                    self.skip_newlines();
                    if self.eat("}") {
                        return Ok(());
                    }
                    if self.ellipsis() {
                        continue;
                    }
                    self.modifiers();
                    if self.at("event") {
                        self.event_decl()?;
                    } else {
                        self.function(true)?;
                    }
                }
            }
            "struct" => {
                self.bump();
                self.feature("item.struct");
                self.type_name()?;
                self.traits()?;
                self.expect("{")?;
                loop {
                    self.skip_newlines();
                    if self.eat("}") {
                        return Ok(());
                    }
                    if self.ellipsis() {
                        continue;
                    }
                    self.modifiers();
                    if self.at("fn") {
                        self.function(false)?;
                    } else {
                        // `any requires_any: [ref Quest]`: one of them is enough [Q39].
                        if self.at("any")
                            && self.peek_at(1).kind == Kind::Word
                            && self.peek_at(2).is(":")
                        {
                            self.bump();
                            self.feature("struct.any_field");
                        }
                        self.word()?;
                        self.expect(":")?;
                        self.ty()?;
                        if self.eat("=") {
                            self.feature("struct.field_default");
                            self.expr()?;
                        }
                        if !self.eat(",") {
                            self.end_of_statement()?;
                        }
                    }
                }
            }
            "enum" => {
                self.bump();
                self.feature("item.enum");
                self.type_name()?;
                self.expect("{")?;
                loop {
                    self.skip_newlines();
                    if self.eat("}") {
                        return Ok(());
                    }
                    if self.ellipsis() {
                        continue;
                    }
                    self.word()?;
                    if self.eat("(") {
                        self.feature("enum.case_values");
                        self.params(")")?;
                    }
                    if !self.eat(",") && !self.at("}") {
                        self.end_of_statement()?;
                    }
                }
            }
            "type" => {
                self.bump();
                self.feature("item.type_alias");
                self.type_name()?;
                self.expect("=")?;
                self.ty()?;
                self.end_of_statement()
            }
            "amount" => {
                self.bump();
                self.feature("item.amount");
                self.type_name()?;
                self.end_of_statement()
            }
            "data" => {
                self.bump();
                self.feature("item.data");
                self.type_name()?;
                self.expect("in")?;
                if !self.at_kind(Kind::Str) {
                    return self.err("a folder in quotes");
                }
                self.bump();
                self.end_of_statement()
            }
            "extend" => {
                self.bump();
                self.feature("item.extend");
                self.word()?;
                while self.eat(".") {
                    self.word()?;
                }
                self.traits()?;
                self.members_block()
            }
            "fn" => self.function(false),
            // A constant at the top of a file [D4].
            "let" => {
                self.bump();
                self.feature("item.let");
                self.word()?;
                if self.eat(":") {
                    self.ty()?;
                }
                self.expect("=")?;
                self.expr()?;
                self.end_of_statement()
            }
            _ => self.err("an item (component, block, item, brush, gizmo, trait, struct, enum, amount, data, extend, fn, let)"),
        }
    }

    fn traits(&mut self) -> R {
        if self.eat(":") {
            self.feature("item.offers_trait");
            self.type_path()?;
            while self.eat(",") {
                self.type_path()?;
            }
        }
        Ok(())
    }

    fn type_path(&mut self) -> R {
        if self.at_kind(Kind::Word) && self.peek_at(1).is(".") {
            self.bump();
            self.bump();
        }
        self.type_name().map(|_| ())
    }

    fn members_block(&mut self) -> R {
        self.expect("{")?;
        loop {
            self.skip_newlines();
            if self.eat("}") {
                return Ok(());
            }
            if self.ellipsis() {
                continue;
            }
            self.member()?;
        }
    }

    // ---- members -------------------------------------------------------------------------

    fn member(&mut self) -> R {
        self.modifiers();
        if self.at("sync") {
            self.bump();
            self.feature("member.sync");
            if self.eat("(") {
                self.word()?;
                self.expect(")")?;
                self.feature("member.sync_scoped");
            }
            if self.at("event") {
                self.feature("member.sync_event");
            } else if !self.at("var") {
                return self.err("`var` or `event` after `sync`");
            }
        }
        let w = self.peek().text.clone();
        match w.as_str() {
            "let" | "var" => {
                self.bump();
                self.feature(if w == "let" {
                    "member.setting"
                } else {
                    "member.state"
                });
                self.word()?;
                if self.eat(":") {
                    self.ty()?;
                }
                if self.eat("=") {
                    self.expr()?;
                } else {
                    self.feature("member.no_starting_value");
                }
                // `merge .mean` [items-1] and `was old` [O5], in either order.
                loop {
                    if self.at("merge") && self.peek_at(1).is(".") {
                        self.bump();
                        self.bump();
                        self.feature("member.merge");
                        self.word()?;
                    } else if self.eat("was") {
                        self.feature("member.was");
                        self.word()?;
                        while self.eat(",") {
                            self.word()?;
                        }
                    } else {
                        break;
                    }
                }
                self.end_of_statement()
            }
            "needs" => {
                self.bump();
                self.feature("member.needs");
                self.word()?;
                self.expect(":")?;
                self.ty()?;
                self.end_of_statement()
            }
            "event" => self.event_decl(),
            "fn" => self.function(false),
            "upgrade" => {
                self.bump();
                self.feature("member.upgrade");
                self.expect("(")?;
                self.word()?;
                self.expect(")")?;
                self.block()
            }
            "predicted" | "on" => self.handler(),
            _ => self.err("a member (let, var, needs, event, fn, on)"),
        }
    }

    fn event_decl(&mut self) -> R {
        self.expect("event")?;
        self.feature("member.event");
        self.word()?;
        if self.eat("(") {
            self.params(")")?;
        }
        self.end_of_statement()
    }

    fn function(&mut self, sig_only_ok: bool) -> R {
        self.expect("fn")?;
        self.feature("member.fn");
        self.word()?;
        self.expect("(")?;
        self.params(")")?;
        if self.eat("->") {
            self.ty()?;
        }
        if self.eat("fails") {
            self.feature("fn.fails");
            self.type_name()?;
        }
        if self.eat("acts") {
            self.feature("fn.acts");
        }
        if self.at("{") {
            self.block()
        } else if self.eat("=>") {
            self.feature("fn.arrow_body");
            self.expr()?;
            self.end_of_statement()
        } else if sig_only_ok {
            self.feature("trait.signature");
            self.end_of_statement()
        } else if self.mode == Mode::Fragment
            && (self.at_kind(Kind::Newline) || self.at_kind(Kind::Eof))
        {
            self.feature("fragment.signature_only");
            self.end_of_statement()
        } else {
            self.err("a function body: `{ … }` or `=> value`")
        }
    }

    /// `name: Type = default`, `..name: Type`, or `…`, up to `close`.
    fn params(&mut self, close: &str) -> R {
        loop {
            if self.eat(close) {
                return Ok(());
            }
            if !self.ellipsis() {
                // `sum amount: int`: a case's value a raise sums [rung 13, E4]. A
                // word only before a name: `sum: int` is a value called `sum`.
                if self.at("sum") && self.peek_at(1).kind == Kind::Word {
                    self.bump();
                    self.feature("param.sum");
                }
                self.word()?;
                // `for length: time`: a label, then the name the body reads [C12].
                if self.at_kind(Kind::Word) && self.peek_at(1).is(":") {
                    self.bump();
                    self.feature("param.inner_name");
                }
                self.expect(":")?;
                if self.eat("..") {
                    self.feature("param.variadic");
                }
                self.ty()?;
                if self.eat("=") {
                    self.feature("param.default");
                    self.expr()?;
                }
            }
            if !self.eat(",") {
                return self.expect(close);
            }
        }
    }

    fn handler(&mut self) -> R {
        if self.eat("predicted") {
            self.feature("handler.predicted");
        }
        self.expect("on")?;
        if self.eat("every") {
            self.feature("handler.every");
            if self.eat("~") {
                self.feature("handler.every_random");
            }
            self.expr()?;
            if self.eat(",") {
                self.expect("chance")?;
                self.expect(":")?;
                self.feature("handler.every_chance");
                self.expr()?;
            }
        } else if self.eat("request") {
            self.feature("handler.request");
            self.word()?;
            self.expect("(")?;
            self.params(")")?;
        } else {
            self.feature("handler.event");
            self.word()?;
            while self.eat(".") {
                self.word()?;
            }
            if self.eat("(") {
                self.handler_args()?;
            }
        }
        self.block()
    }

    /// Handler parentheses hold parameters (`player: Player`) or, for input, the action
    /// itself (`@game:grapple`).
    fn handler_args(&mut self) -> R {
        loop {
            if self.eat(")") {
                return Ok(());
            }
            if !self.ellipsis() {
                if self.at_kind(Kind::Word) && self.peek_at(1).is(":") {
                    self.bump();
                    self.bump();
                    self.ty()?;
                } else {
                    self.feature("handler.arg_value");
                    self.expr()?;
                }
            }
            if !self.eat(",") {
                return self.expect(")");
            }
        }
    }

    // ---- types ---------------------------------------------------------------------------

    fn ty(&mut self) -> R {
        self.deeper(Self::ty_here)
    }

    fn ty_here(&mut self) -> R {
        if self.ellipsis() {
            return Ok(());
        }
        if self.eat("ref") {
            self.feature("type.ref");
        }
        if self.eat("[") {
            self.ty()?;
            if self.eat(":") {
                self.feature("type.map");
                self.ty()?;
            } else {
                self.feature("type.list");
            }
            self.expect("]")?;
        } else if matches!(self.peek().kind, Kind::Int | Kind::Float | Kind::Quantity)
            || self.at("-")
        {
            self.feature("type.range");
            self.binary(7)?;
            self.expect("..")?;
            self.binary(7)?;
            if self.eat("step") {
                self.feature("type.range_step");
                self.binary(7)?;
            }
        } else if self.at_kind(Kind::Word) {
            let t = self.bump();
            if self.at(".") && !is_type_name(&t) {
                self.bump();
                self.feature("type.mod_qualified");
                self.type_name()?;
            } else if !is_type_name(&t) && !PRIMS.contains(&t.text.as_str()) {
                self.pos -= 1;
                return self.err("a type");
            }
            if self.at("<") {
                self.bump();
                self.feature("type.generic");
                self.ty()?;
                while self.eat(",") {
                    self.ty()?;
                }
                self.expect(">")?;
            }
            if self.eat("with") {
                self.feature("type.with");
                self.type_name()?;
                while self.at(",") && is_type_name(self.peek_at(1)) && !self.peek_at(2).is(":") {
                    self.bump();
                    self.type_name()?;
                }
            }
        } else {
            return self.err("a type");
        }
        if self.eat("?") {
            self.feature("type.optional");
        }
        Ok(())
    }

    // ---- statements ----------------------------------------------------------------------

    fn block(&mut self) -> R {
        self.deeper(Self::block_here)
    }

    fn block_here(&mut self) -> R {
        self.expect("{")?;
        loop {
            self.skip_newlines();
            if self.eat("}") {
                return Ok(());
            }
            if self.at_kind(Kind::Eof) {
                return self.err("`}`");
            }
            self.statement()?;
        }
    }

    fn statement(&mut self) -> R {
        if self.ellipsis() {
            return self.end_of_statement();
        }
        let w = self.peek().text.clone();
        match (self.peek().kind.clone(), w.as_str()) {
            (Kind::Word, "let") | (Kind::Word, "var") => {
                self.bump();
                self.feature("stmt.local");
                self.word()?;
                if self.eat(":") {
                    self.ty()?;
                }
                self.expect("=")?;
                self.expr()?;
                self.end_of_statement()
            }
            (Kind::Word, "for") => {
                self.bump();
                self.feature("stmt.for");
                self.binding()?;
                if self.eat(",") {
                    self.feature("stmt.for_pair");
                    self.binding()?;
                }
                self.expect("in")?;
                self.expr()?;
                self.block()
            }
            (Kind::Word, "while") => {
                self.bump();
                self.feature("stmt.while");
                self.expr()?;
                self.block()
            }
            (Kind::Word, "break") | (Kind::Word, "continue") => {
                self.bump();
                self.feature("stmt.break_continue");
                self.end_of_statement()
            }
            (Kind::Word, "defer") => {
                self.bump();
                self.feature("stmt.defer");
                self.block()
            }
            (Kind::Word, "server") if self.peek_at(1).is("{") => {
                self.bump();
                self.feature("stmt.server_block");
                self.block()
            }
            (Kind::Word, "emit") => {
                self.bump();
                self.feature("stmt.emit");
                self.word()?;
                if self.eat("(") {
                    self.args(")")?;
                }
                self.end_of_statement()
            }
            _ => {
                self.expr()?;
                if ["=", "+=", "-=", "*=", "/="].iter().any(|op| self.at(op)) {
                    self.bump();
                    self.feature("stmt.assign");
                    self.expr()?;
                }
                self.end_of_statement()
            }
        }
    }

    fn binding(&mut self) -> R {
        self.word()?;
        if self.eat(":") {
            self.feature("stmt.for_type_filter");
            self.ty()?;
        }
        Ok(())
    }

    // ---- expressions ---------------------------------------------------------------------

    pub fn expr(&mut self) -> R {
        // closures: x => …, (a, b) => …
        if self.at_kind(Kind::Word) && self.peek_at(1).is("=>") && !is_type_name(self.peek()) {
            self.bump();
            self.bump();
            self.feature("expr.closure");
            return self.expr();
        }
        if self.at("(") && self.closure_params_ahead() {
            while !self.eat(")") {
                self.bump();
            }
            self.expect("=>")?;
            self.feature("expr.closure");
            return self.expr();
        }
        self.binary(1)
    }

    fn closure_params_ahead(&self) -> bool {
        let mut i = 1;
        loop {
            let t = self.peek_at(i);
            if t.is(")") {
                return self.peek_at(i + 1).is("=>");
            }
            if !(t.kind == Kind::Word || t.is(",")) {
                return false;
            }
            i += 1;
        }
    }

    fn infix_prec(&self) -> Option<(u8, &'static str)> {
        let t = self.peek();
        let s = t.text.as_str();
        if !matches!(t.kind, Kind::Punct | Kind::Word) {
            return None;
        }
        Some(match s {
            "??" => (2, "expr.or_else"),
            "||" => (3, "expr.or"),
            "&&" => (4, "expr.and"),
            "==" | "!=" | "<" | "<=" | ">" | ">=" => (5, "expr.compare"),
            "in" => (5, "expr.in"),
            ".." => (6, "expr.range"),
            "until" | "down_to" | "step" => (6, "expr.range_word"),
            "+" | "-" => (7, "expr.add"),
            "*" | "/" | "%" => (8, "expr.mul"),
            "div" => (8, "expr.div"),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8) -> R {
        self.unary()?;
        while let Some((prec, feat)) = self.infix_prec() {
            if prec < min {
                break;
            }
            self.bump();
            self.feature(feat);
            if feat == "expr.or_else"
                && (self.at("return") || self.at("continue") || self.at("break") || self.at("fail"))
            {
                self.feature("expr.or_else_control");
            }
            self.binary(prec + 1)?;
        }
        Ok(())
    }

    fn unary(&mut self) -> R {
        self.deeper(Self::unary_here)
    }

    fn unary_here(&mut self) -> R {
        if self.at("!") || self.at("-") || self.at("~") {
            self.bump();
            self.feature("expr.unary");
            return self.unary();
        }
        self.postfix()
    }

    fn postfix(&mut self) -> R {
        self.primary()?;
        loop {
            if self.at("(") {
                self.bump();
                self.feature("expr.call");
                self.args(")")?;
            } else if self.at(".") {
                self.bump();
                self.word()?;
            } else if self.at("?.") {
                self.bump();
                self.feature("expr.optional_member");
                self.word()?;
            } else if self.at("?") {
                self.bump();
                self.feature("expr.optional_component");
            } else if self.at("[") {
                self.bump();
                self.feature("expr.index");
                self.args("]")?;
            } else {
                return Ok(());
            }
        }
    }

    fn args(&mut self, close: &str) -> R {
        loop {
            if self.eat(close) {
                return Ok(());
            }
            if !self.ellipsis() {
                let t = self.peek().clone();
                if matches!(t.kind, Kind::Word) && self.peek_at(1).is(":") {
                    self.bump();
                    self.bump();
                    self.feature("expr.labelled_arg");
                }
                self.expr()?;
            }
            if !self.eat(",") {
                return self.expect(close);
            }
        }
    }

    fn primary(&mut self) -> R {
        if self.ellipsis() {
            return Ok(());
        }
        let t = self.peek().clone();
        match t.kind {
            Kind::Int | Kind::Float => {
                self.bump();
                Ok(())
            }
            Kind::Quantity => {
                self.bump();
                self.feature("expr.quantity");
                Ok(())
            }
            Kind::Str => {
                self.bump();
                if t.text.contains('{') {
                    self.feature("expr.interpolation");
                }
                Ok(())
            }
            Kind::Asset => {
                self.bump();
                self.feature("expr.asset");
                Ok(())
            }
            Kind::Clock => {
                self.bump();
                self.feature("expr.clock_time");
                Ok(())
            }
            Kind::Punct => match t.text.as_str() {
                "(" => {
                    self.bump();
                    self.expr()?;
                    self.expect(")")
                }
                "[" => self.list_or_map(),
                "." => {
                    self.bump();
                    self.feature("expr.enum_shorthand");
                    self.word()?;
                    Ok(())
                }
                _ => self.err("a value"),
            },
            Kind::Word => match t.text.as_str() {
                "if" => self.if_expr(),
                "match" => self.match_expr(),
                "wait" => self.wait_expr(),
                "start" => {
                    self.bump();
                    self.feature("expr.start");
                    self.postfix()
                }
                "try" => {
                    self.bump();
                    self.feature("expr.try");
                    self.binary(9)
                }
                "return" => {
                    self.bump();
                    self.feature("stmt.return");
                    if !(self.at_kind(Kind::Newline)
                        || self.at("}")
                        || self.at(";")
                        || self.at_kind(Kind::Eof))
                    {
                        self.expr()?;
                    }
                    Ok(())
                }
                "fail" => {
                    self.bump();
                    self.feature("stmt.fail");
                    self.expr()
                }
                "continue" | "break" => {
                    self.bump();
                    Ok(())
                }
                "none" | "true" | "false" | "self" | "me" => {
                    self.bump();
                    Ok(())
                }
                w if RESERVED.contains(&w) => self.err("a value"),
                _ => {
                    self.bump();
                    Ok(())
                }
            },
            _ => self.err("a value"),
        }
    }

    fn list_or_map(&mut self) -> R {
        self.expect("[")?;
        if self.eat(":") {
            self.feature("expr.empty_map");
            return self.expect("]");
        }
        if self.eat("]") {
            self.feature("expr.list");
            return Ok(());
        }
        self.skip_newlines();
        self.expr()?;
        let is_map = self.eat(":");
        if is_map {
            self.feature("expr.map");
            self.expr()?;
        } else {
            self.feature("expr.list");
        }
        loop {
            if self.eat("]") {
                return Ok(());
            }
            self.expect(",")?;
            if self.eat("]") {
                return Ok(());
            }
            self.expr()?;
            if is_map {
                self.expect(":")?;
                self.expr()?;
            }
        }
    }

    /// An `if` and its `else if`s, in a loop: a chain of any length takes no more
    /// stack than one `if` (a recursion for each `else if` overflowed the compiler's
    /// stack on a chain of thousands).
    fn if_expr(&mut self) -> R {
        loop {
            self.expect("if")?;
            self.feature("stmt.if");
            if self.eat("let") {
                self.feature("stmt.if_let");
                self.pattern()?;
                self.expect("=")?;
                self.expr()?;
            } else if self.at("mod")
                && self.peek_at(1).kind == Kind::Word
                && self.peek_at(2).is("{")
            {
                self.bump();
                self.bump();
                self.feature("stmt.if_mod");
            } else {
                self.expr()?;
            }
            self.block()?;
            if !self.eat("else") {
                return Ok(());
            }
            if !self.at("if") {
                return self.block();
            }
        }
    }

    fn match_expr(&mut self) -> R {
        self.expect("match")?;
        self.feature("expr.match");
        self.expr()?;
        self.expect("{")?;
        loop {
            self.skip_newlines();
            if self.eat("}") {
                return Ok(());
            }
            if self.ellipsis() {
                continue;
            }
            self.pattern()?;
            if self.eat("where") {
                self.feature("match.where");
                self.expr()?;
            }
            self.expect("=>")?;
            if self.at("{") {
                self.block()?;
            } else {
                self.statement_in_arm()?;
            }
            if self.eat(",") {
                self.feature("match.comma");
            }
        }
    }

    /// An arm's right side: an expression, or a statement such as an assignment.
    fn statement_in_arm(&mut self) -> R {
        self.expr()?;
        if ["=", "+=", "-=", "*=", "/="].iter().any(|op| self.at(op)) {
            self.bump();
            self.feature("match.arm_assign");
            self.expr()?;
        }
        Ok(())
    }

    fn pattern(&mut self) -> R {
        self.deeper(Self::pattern_here)
    }

    fn pattern_here(&mut self) -> R {
        if self.ellipsis() {
            return Ok(());
        }
        let t = self.peek().clone();
        match t.kind {
            Kind::Int | Kind::Float | Kind::Quantity | Kind::Str | Kind::Asset => {
                self.bump();
                self.feature("pattern.literal");
                Ok(())
            }
            Kind::Punct if t.text == "." => {
                self.bump();
                self.feature("pattern.enum_case");
                self.word()?;
                if self.eat("(") {
                    loop {
                        if self.eat(")") {
                            return Ok(());
                        }
                        self.pattern()?;
                        if !self.eat(",") {
                            return self.expect(")");
                        }
                    }
                }
                Ok(())
            }
            Kind::Word => {
                self.bump();
                match t.text.as_str() {
                    "none" | "else" | "_" | "true" | "false" => Ok(()),
                    _ if is_type_name(&t) => {
                        // a type on its own: `Player =>`, `Entity with Effects =>`
                        self.feature("pattern.type_alone");
                        if self.eat("with") {
                            self.feature("pattern.type_with");
                            self.type_name()?;
                            while self.at(",") && is_type_name(self.peek_at(1)) {
                                self.bump();
                                self.type_name()?;
                            }
                        }
                        Ok(())
                    }
                    _ => {
                        if self.eat(":") {
                            let n = self.peek().clone();
                            if is_type_name(&n) || PRIMS.contains(&n.text.as_str()) {
                                self.feature("pattern.typed");
                                self.ty()?;
                            } else {
                                // a labelled value inside a case: `.item(kind, count: _)`
                                self.feature("pattern.labelled");
                                self.pattern()?;
                            }
                        }
                        Ok(())
                    }
                }
            }
            _ => self.err("a pattern"),
        }
    }

    /// A `??` after a wait is what the wait gives: its operands stop before `??`
    /// (`binary(3)`), as the tree parser's do.
    fn wait_expr(&mut self) -> R {
        self.expect("wait")?;
        if self.eat("until") {
            self.feature("wait.until");
            self.binary(3)?;
        } else if self.at("first") && self.peek_at(1).is("{") {
            self.bump();
            self.bump();
            self.feature("wait.first");
            loop {
                self.skip_newlines();
                if self.eat("}") {
                    break;
                }
                if self.ellipsis() {
                    continue;
                }
                // `until <condition>` or a plain pattern: an expression either way.
                let _ = self.eat("until");
                self.expr()?;
                self.expect("=>")?;
                if self.at("{") {
                    self.block()?;
                } else {
                    self.expr()?;
                }
            }
        } else {
            self.feature("wait.value");
            self.binary(3)?;
        }
        if self.at(",") && self.peek_at(1).is("at_most") {
            self.bump();
        }
        if self.eat("at_most") {
            self.feature("wait.at_most");
            self.expect(":")?;
            self.binary(3)?;
        }
        Ok(())
    }
}
