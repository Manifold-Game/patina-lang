//! The lossless syntax tree: every byte of a file is in exactly one token, and
//! tokens sit in nodes. Comments, spaces and line breaks the grammar ignores are
//! trivia tokens beside the tokens they surround, so the tree prints back to the file
//! byte for byte (the formatter, quick fixes and tooltips from comments need that).

use std::fmt;

use crate::text::TextRange;

/// What a token or node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SyntaxKind {
    // ---- tokens ----
    /// Spaces and tabs.
    Whitespace,
    /// `// …` to the end of the line.
    Comment,
    /// A line break that does not end a statement (inside brackets, after an operator,
    /// before a method chain).
    LineBreak,
    /// A line break that ends a statement.
    Newline,
    /// A word: names, types and keywords alike. The parser decides which (keywords are
    /// contextual, grammar "Lexical structure").
    Ident,
    Int,
    Float,
    /// A number with a unit glued on: `8min`, `18m/s`.
    Quantity,
    Str,
    /// `@base:door_creak`
    Asset,
    /// `20:00`
    Clock,
    /// Punctuation and operators (`+=`, `{`, `=>`); the text says which.
    Punct,
    /// A character the lexer does not know, or an unterminated string.
    ErrorToken,

    // ---- nodes ----
    SourceFile,
    Component,
    /// `sync var clicks = 0` (state) or `var` alone.
    VarMember,
    /// `sync`, `sync(owner)`.
    SyncModifier,
    /// `was items_on_belt, load`: a var's old names, newest first [O5].
    WasClause,
    /// `upgrade(old) { … }`: how a saved component from an older release becomes
    /// this one [O5].
    UpgradeMember,
    /// `let name = …` in a component: a setting.
    SettingMember,
    Handler,
    /// The event a handler reacts to: `use`, `entity.motion.ended`.
    EventRef,
    ParamList,
    Param,
    /// A declared name.
    Name,
    TypeRef,
    Block,
    LetStmt,
    AssignStmt,
    IfStmt,
    ElseBranch,
    ReturnStmt,
    ExprStmt,
    Literal,
    NameRef,
    ParenExpr,
    PrefixExpr,
    BinaryExpr,
    FieldExpr,
    CallExpr,
    ArgList,
    Arg,
    /// `label:` before an argument.
    Label,
    /// `enum Axis { yaw, pitch, roll }`.
    EnumItem,
    /// One case of an enum.
    EnumCase,
    /// `needs hinge: Hinge`: a sibling component.
    NeedsMember,
    /// `event opened`.
    EventMember,
    /// `pub fn toggle() { … }` or `fn` alone.
    FnMember,
    /// `-> Type` after a function's parameters.
    RetType,
    /// `emit opened`.
    EmitStmt,
    /// `if c { a } else { b }` used as a value.
    IfExpr,
    /// A host prelude item: `host fn Player.tell(message: text) = "Player.tell"`.
    HostItem,
    /// `pub amount Coins`: a conserved amount type [O7].
    AmountItem,
    /// `with CoinPurse, Health` after a type [C2, T8].
    WithClause,
    /// `fails AmountError` after a function's result [A1].
    FailsClause,
    /// `try expr`: pass a failure up unchanged [A1].
    TryExpr,
    /// `match x { … }` [O1].
    MatchExpr,
    /// One arm of a match: a pattern, `=>`, a value or a block.
    MatchArm,
    /// A match arm's pattern.
    Pattern,
    /// `.not_enough`: an enum case whose enum the context gives [M5].
    DotCase,
    /// `fail .gone` [A1].
    FailStmt,
    /// `while cond { … }`.
    WhileStmt,
    /// `for n in list { … }` [M8].
    ForStmt,
    /// `defer { … }`: runs when its block ends, however it ends [H5].
    DeferStmt,
    /// `server { … }`: in predicted code, runs only on the server [P2].
    ServerStmt,
    /// `let name = value` after `if`: `if let team = hill.only_team(Side) { … }` [F1].
    IfLet,
    /// `wait 7s`, `wait until c`, `wait first { … }` [M2, O4].
    WaitExpr,
    /// One arm of `wait first`: `until c => …`, `7s => …`, `call() => …`.
    RaceArm,
    /// `start f()`: a task alongside [M3].
    StartExpr,
    /// `[3, 2, 1]`.
    ListExpr,
    /// `x?.name`: the member when `x` isn't `none` [F1].
    OptFieldExpr,
    /// `struct Pull: Motion { toward: Vec3 … fn step(…) … }`: plain data [A4].
    StructItem,
    /// `toward: Vec3` or `count: int = 1` in a struct [A4, Q2].
    FieldMember,
    /// `trait Motion { fn step(…) -> Step }`: what a type promises [X3].
    TraitItem,
    /// `extend Motions { fn pull(…) … }`: functions added to a type.
    ExtendItem,
    /// `: Motion, Freezable` after a struct's or component's name [X3].
    TraitList,
    /// Something the parser could not read; its tokens are kept.
    Error,
}

impl SyntaxKind {
    pub fn is_trivia(self) -> bool {
        matches!(
            self,
            SyntaxKind::Whitespace | SyntaxKind::Comment | SyntaxKind::LineBreak
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyntaxToken {
    pub kind: SyntaxKind,
    pub range: TextRange,
    pub text: String,
}

impl fmt::Debug for SyntaxToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}@{} {:?}", self.kind, self.range, self.text)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyntaxNode {
    pub kind: SyntaxKind,
    pub range: TextRange,
    pub children: Vec<SyntaxElement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyntaxElement {
    Node(SyntaxNode),
    Token(SyntaxToken),
}

impl SyntaxElement {
    pub fn range(&self) -> TextRange {
        match self {
            SyntaxElement::Node(n) => n.range,
            SyntaxElement::Token(t) => t.range,
        }
    }
    pub fn kind(&self) -> SyntaxKind {
        match self {
            SyntaxElement::Node(n) => n.kind,
            SyntaxElement::Token(t) => t.kind,
        }
    }
}

impl SyntaxNode {
    /// Child nodes, in order.
    pub fn nodes(&self) -> impl Iterator<Item = &SyntaxNode> {
        self.children.iter().filter_map(|c| match c {
            SyntaxElement::Node(n) => Some(n),
            SyntaxElement::Token(_) => None,
        })
    }

    /// Child tokens that are not trivia, in order.
    pub fn tokens(&self) -> impl Iterator<Item = &SyntaxToken> {
        self.children.iter().filter_map(|c| match c {
            SyntaxElement::Token(t) if !t.kind.is_trivia() => Some(t),
            _ => None,
        })
    }

    pub fn node(&self, kind: SyntaxKind) -> Option<&SyntaxNode> {
        self.nodes().find(|n| n.kind == kind)
    }

    /// The first child token with this text (`=`, `sync`, `else`).
    pub fn token_text(&self, text: &str) -> Option<&SyntaxToken> {
        self.tokens().find(|t| t.text == text)
    }

    pub fn token_kind(&self, kind: SyntaxKind) -> Option<&SyntaxToken> {
        self.tokens().find(|t| t.kind == kind)
    }

    /// The node's text, trivia included.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write_text(&mut out);
        out
    }

    fn write_text(&self, out: &mut String) {
        for c in &self.children {
            match c {
                SyntaxElement::Node(n) => n.write_text(out),
                SyntaxElement::Token(t) => out.push_str(&t.text),
            }
        }
    }

    /// Every token below this one, in source order.
    pub fn descendant_tokens(&self) -> Vec<&SyntaxToken> {
        let mut out = Vec::new();
        for c in &self.children {
            match c {
                SyntaxElement::Node(n) => out.extend(n.descendant_tokens()),
                SyntaxElement::Token(t) => out.push(t),
            }
        }
        out
    }

    /// Every node below this one, depth first, this one included.
    pub fn descendants(&self) -> Vec<&SyntaxNode> {
        let mut out = vec![self];
        for n in self.nodes() {
            out.extend(n.descendants());
        }
        out
    }

    fn fmt_indented(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        writeln!(
            f,
            "{:indent$}{:?}@{}",
            "",
            self.kind,
            self.range,
            indent = depth * 2
        )?;
        for c in &self.children {
            match c {
                SyntaxElement::Node(n) => n.fmt_indented(f, depth + 1)?,
                SyntaxElement::Token(t) if !t.kind.is_trivia() => {
                    writeln!(f, "{:indent$}{:?}", "", t, indent = (depth + 1) * 2)?
                }
                SyntaxElement::Token(_) => {}
            }
        }
        Ok(())
    }
}

impl fmt::Debug for SyntaxNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_indented(f, 0)
    }
}

/// Builds a tree from start, token and finish events. A checkpoint marks a place in
/// the open node so a node can be started there later, wrapping what was parsed since
/// (how a binary expression wraps its already-parsed left side).
pub(crate) struct Builder {
    stack: Vec<(SyntaxKind, Vec<SyntaxElement>)>,
}

#[derive(Clone, Copy)]
pub(crate) struct Checkpoint(usize);

impl Builder {
    pub fn new() -> Self {
        Builder { stack: Vec::new() }
    }

    pub fn start(&mut self, kind: SyntaxKind) {
        self.stack.push((kind, Vec::new()));
    }

    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint(self.stack.last().map_or(0, |(_, c)| c.len()))
    }

    pub fn start_at(&mut self, cp: Checkpoint, kind: SyntaxKind) {
        let (_, children) = self.stack.last_mut().expect("an open node");
        let moved = children.split_off(cp.0.min(children.len()));
        self.stack.push((kind, moved));
    }

    pub fn token(&mut self, token: SyntaxToken) {
        let (_, children) = self.stack.last_mut().expect("an open node");
        children.push(SyntaxElement::Token(token));
    }

    pub fn finish(&mut self, at: u32) {
        let (kind, children) = self.stack.pop().expect("an open node");
        let node = make(kind, children, at);
        match self.stack.last_mut() {
            Some((_, parent)) => parent.push(SyntaxElement::Node(node)),
            None => self
                .stack
                .push((SyntaxKind::SourceFile, vec![SyntaxElement::Node(node)])),
        }
    }

    /// Close the root and return it.
    pub fn root(mut self, at: u32) -> SyntaxNode {
        while self.stack.len() > 1 {
            self.finish(at);
        }
        let (kind, children) = self.stack.pop().expect("a root");
        make(kind, children, at)
    }
}

fn make(kind: SyntaxKind, children: Vec<SyntaxElement>, at: u32) -> SyntaxNode {
    let range = match (children.first(), children.last()) {
        (Some(a), Some(b)) => TextRange::new(a.range().start, b.range().end),
        _ => TextRange::empty(at),
    };
    SyntaxNode {
        kind,
        range,
        children,
    }
}
