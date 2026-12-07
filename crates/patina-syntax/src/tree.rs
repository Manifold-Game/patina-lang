//! The lossless syntax tree: every byte of a file is in exactly one token, and
//! tokens sit in nodes. Comments, spaces and line breaks the grammar ignores are
//! trivia tokens beside the tokens they surround, so the tree prints back to the file
//! byte for byte (the formatter, quick fixes and tooltips from comments need that).

use std::fmt;

use crate::text::TextRange;

/// How deep code may nest: 256 levels [review 2026-11-11, call K].
///
/// A node's nesting depth is the number of nodes that [`SyntaxKind::nests`] among it
/// and its ancestors: expression nodes, `Block`s and `else` branches. So one level is
/// one pair of parentheses, one list, one prefix operator, one operator of a chain
/// (`a + a + a` puts its first `a` three deep: two operators and the name), one `.x`
/// or `()` of a chain, one call inside an argument, one nested block, or one `else if`
/// link. An `if` used as a value inside another costs two: the `if` and its block.
///
/// **The guarantee.** Every tree [`crate::parse_file`] and [`crate::parse_expr_at`]
/// return, for any input at all, valid or broken, has
/// [`SyntaxNode::nesting_depth`]` <= MAX_NESTING`. Code nested deeper is one syntax
/// error at the token where it goes too deep, and that code is kept flat, as tokens
/// in one [`SyntaxKind::Error`] node. A stage that walks a tree by recursing once per
/// expression, block or `else` branch therefore recurses at most `MAX_NESTING` deep
/// and needs no depth check or diagnostic of its own.
///
/// A piece of text parsed on its own (an interpolation) starts counting at the depth
/// its caller passes to [`crate::parse_expr_at`], so the bound holds through
/// `"{…}"` when the caller passes the depth of the string it came from.
pub const MAX_NESTING: usize = 256;

/// The most ancestors any node of a returned tree has, counting every kind of node:
/// between two nodes that nest there are at most two that do not (an argument list and
/// its argument, an `if` and its `let`), and a handful above the first block.
///
/// Everything in this crate that walks or drops a tree is a loop, so none of it
/// depends on this. It is for code elsewhere that recurses over raw children.
pub const MAX_TREE_DEPTH: usize = 3 * MAX_NESTING + 16;

/// The stack every host runs the compiler on, in bytes (`specs/compiler-depth.md`):
/// the command line and the language server on a thread of this size, a wasm build of
/// the compiler linked with it (`-C link-arg=-zstack-size=16777216`).
///
/// Code nests at most [`MAX_NESTING`] levels, so a stage that recurses once a level
/// needs the levels times what a level costs it. Measured on 2026-11-21 at the deepest
/// the parser takes (`crates/patina-depth`, `depth-probe`): at most 1,545 KiB (the
/// checker on nested races) in a debug build natively, 930 KiB in a release build,
/// 756 and 378 KiB on wasm32. Each stage is held to [`STAGE_STACK`], a quarter, so a
/// level can grow two and a half times dearer before a test says so, and four times
/// more before a debug build would overflow.
pub const COMPILER_STACK: usize = 16 * 1024 * 1024;

/// The most stack any one stage of the compiler (the parser, the checker, lowering,
/// the backend's link, a drop) may use on the deepest code the language allows, in a
/// debug build on any target: a quarter of [`COMPILER_STACK`]. The depth tests measure
/// every stage against it (`crates/patina-depth/tests/every_stage.rs`).
pub const STAGE_STACK: usize = COMPILER_STACK / 4;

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
    /// `@waits`: a mark's word, with its `@` ([`SyntaxKind::Mark`]). An `@` before a
    /// word with no `:namespace` after it.
    MarkWord,
    /// `20:00`
    Clock,
    /// Punctuation and operators (`+=`, `{`, `=>`); the text says which.
    Punct,
    /// A character the lexer does not know, or an unterminated string.
    ErrorToken,
    /// Text of a [`SyntaxKind::Text`] literal around its interpolations, as written:
    /// `"Bought ` and `."` in `"Bought {count}."` [FL C33].
    TextPiece,
    /// The `{` that opens an interpolation in text.
    InterpOpen,
    /// The `}` that closes an interpolation in text.
    InterpClose,

    // ---- nodes ----
    SourceFile,
    /// A declaration of one of the host's kinds, read by its shape: a word, then a
    /// name and members (`component Door { … }`), `for` a type and members
    /// (`gizmo for Hinge { … }`), a name `in` a folder (`data Chapter in "quests/"`)
    /// or a name alone (`amount Coins`). [`SyntaxKind::Modifier`]s may stand before
    /// the word. The host's surface profile says what the word declares.
    KindItem,
    /// A word that marks what follows it, perhaps with one word in brackets:
    /// `client` of `client component`, `sync(owner)` of `sync(owner) var`, `unique`
    /// of `unique struct`. The host's surface profile says what it means and where
    /// it may stand.
    Modifier,
    /// `word { … }` as a statement: a block that runs in one of the host's contexts
    /// (`server { … }`).
    ContextBlock,
    /// `request sell` in `on request sell(…)`: a trigger of one of the host's
    /// families, by its name. `every` is the core's word, never a family.
    TriggerFamily,
    /// `, chance: 0.05` after an `on every` interval: one of the host's options on
    /// a trigger.
    TriggerOption,
    /// `merge .mean` after a var's starting value: one of the host's clauses on a
    /// var, a word and a `.case`.
    VarClause,
    /// `0.0..0.2`, `1..8`, `0..100 step 5` as a setting's type: a slider's ends, and
    /// its notches [E6].
    RangeType,
    /// `step 5` after a range type: the notches values snap to [E6].
    StepClause,
    /// `sync var clicks = 0` (state) or `var` alone.
    VarMember,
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
    /// `import beltworks.Conveyor` or `import beltworks.Conveyor as Belt`: a
    /// dependency's `pub` name, named in this file by the last word [D6, X1].
    ImportItem,
    /// `pub type Critter = Entity with Stats, Brain`: a name for a type and the
    /// components it carries [F12, F16].
    TypeAlias,
    /// `ref` before a type: the id of a record of that type in the same data [Q6].
    RefMark,
    /// `acts` after a function's signature: a trait's function, or a struct's
    /// offering one, that may change the world [Q5, rung 13 question 2].
    ActsMark,
    /// `with CoinPurse, Health` after a type [C2, T8].
    WithClause,
    /// `fails AmountError` after a function's result [A1].
    FailsClause,
    /// `needs "item.give"` or `needs "entity.others" when owner` on a host function:
    /// the permission node a mod lists in its `[permissions] uses` for the call, and
    /// the parameter whose argument, when given, is what needs it [FL C09].
    NeedsClause,
    /// `try expr`: pass a failure up unchanged [A1].
    TryExpr,
    /// `match x { … }` [O1].
    MatchExpr,
    /// One arm of a match: a pattern, `=>`, a value or a block.
    MatchArm,
    /// A match arm's pattern.
    Pattern,
    /// `where cond` after an arm's pattern: the arm is taken only when it holds.
    Guard,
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
    /// `let name = value` after `if`: `if let team = hill.only_team(Side) { … }` [F1].
    IfLet,
    /// `mod name` after `if`: `if mod beltworks { … }`, which runs when an optional
    /// dependency is loaded [X5; crossmod-1 O].
    IfMod,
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
    /// `foe => foe.Health.current`, `(a, b) => a + b`: a closure [T2, T3].
    ClosureExpr,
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
    /// `beltworks.` before a type's name: the mod it belongs to [X1].
    ModQualifier,
    /// One value of a case in a pattern: `need`, `_` or `count: _` in
    /// `.item(kind, count: _)` [A3].
    CaseValue,
    /// `listings[id]`: one value of a map by its key [A5].
    IndexExpr,
    /// `[:]`, `[1: "a", 2: "b"]`: a map written out [A5].
    MapExpr,
    /// `break` [M8].
    BreakStmt,
    /// `continue` [M8].
    ContinueStmt,
    /// Text with `{…}` in it, where a value stands: its [`SyntaxKind::TextPiece`]s and
    /// an [`SyntaxKind::Interp`] for each `{…}`, so the code inside is in the tree as
    /// any code is [C11; FL C33]. Text with no `{…}` is a [`SyntaxKind::Str`] token
    /// in a [`SyntaxKind::Literal`].
    Text,
    /// One `{…}` of a [`SyntaxKind::Text`]: the braces and the expression between.
    Interp,
    /// `@reads(count, Entity.position)` before an item or a member of an interface:
    /// a mark, its word and what it names in brackets ([`crate::ast::Mark`]). An
    /// interface's text says with marks what a mod's checker works out of its code
    /// (`@computes_only`, `@waits`) and what the host's marks say (`@predicted`).
    Mark,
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

    /// Whether a node of this kind is an expression (what `ast::Expr` wraps).
    pub fn is_expr(self) -> bool {
        matches!(
            self,
            SyntaxKind::Literal
                | SyntaxKind::NameRef
                | SyntaxKind::ParenExpr
                | SyntaxKind::PrefixExpr
                | SyntaxKind::BinaryExpr
                | SyntaxKind::FieldExpr
                | SyntaxKind::CallExpr
                | SyntaxKind::IfExpr
                | SyntaxKind::TryExpr
                | SyntaxKind::MatchExpr
                | SyntaxKind::DotCase
                | SyntaxKind::WaitExpr
                | SyntaxKind::StartExpr
                | SyntaxKind::ListExpr
                | SyntaxKind::OptFieldExpr
                | SyntaxKind::ClosureExpr
                | SyntaxKind::IndexExpr
                | SyntaxKind::MapExpr
                | SyntaxKind::Text
        )
    }

    /// Whether a node of this kind is one level of nesting ([`MAX_NESTING`]): an
    /// expression, a block, or an `else` branch.
    pub fn nests(self) -> bool {
        self.is_expr() || matches!(self, SyntaxKind::Block | SyntaxKind::ElseBranch)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyntaxToken {
    pub kind: SyntaxKind,
    pub range: TextRange,
    pub text: String,
}

impl SyntaxToken {
    /// Whether this is text that never closed on its line (no closing quote, a `{`
    /// never closed, or a `\` last on the line). The lexer makes it an
    /// [`SyntaxKind::ErrorToken`], never a [`SyntaxKind::Str`]; the parser reports it
    /// once and keeps it in an [`SyntaxKind::Error`] node.
    pub fn is_unclosed_text(&self) -> bool {
        self.kind == SyntaxKind::ErrorToken && self.text.starts_with('"')
    }
}

impl fmt::Debug for SyntaxToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}@{} {:?}", self.kind, self.range, self.text)
    }
}

/// A node of the tree. It owns its children.
///
/// Nothing here recurses over the tree: dropping, cloning, comparing, printing and
/// every walk is a loop with its own stack on the heap, so none of them can overflow
/// the machine's stack however deep a tree is.
pub struct SyntaxNode {
    pub kind: SyntaxKind,
    pub range: TextRange,
    pub children: Vec<SyntaxElement>,
}

impl Drop for SyntaxNode {
    fn drop(&mut self) {
        if !self
            .children
            .iter()
            .any(|c| matches!(c, SyntaxElement::Node(_)))
        {
            return;
        }
        // Take every node below this one apart from the top down: each is emptied
        // before it is dropped, so its own drop finds no nodes and stops above.
        let mut work = std::mem::take(&mut self.children);
        while let Some(element) = work.pop() {
            if let SyntaxElement::Node(mut node) = element {
                work.append(&mut node.children);
            }
        }
    }
}

impl Clone for SyntaxNode {
    fn clone(&self) -> Self {
        // One entry per node being copied: the original, how many of its children
        // are done, and the copies so far.
        let mut stack: Vec<(&SyntaxNode, usize, Vec<SyntaxElement>)> =
            vec![(self, 0, Vec::with_capacity(self.children.len()))];
        loop {
            let (node, done, copies) = stack.last_mut().expect("a node being copied");
            let node: &SyntaxNode = node;
            match node.children.get(*done) {
                Some(SyntaxElement::Token(t)) => {
                    *done += 1;
                    copies.push(SyntaxElement::Token(t.clone()));
                }
                Some(SyntaxElement::Node(child)) => {
                    *done += 1;
                    stack.push((child, 0, Vec::with_capacity(child.children.len())));
                }
                None => {
                    let (node, _, children) = stack.pop().expect("a node being copied");
                    let copy = SyntaxNode {
                        kind: node.kind,
                        range: node.range,
                        children,
                    };
                    match stack.last_mut() {
                        Some((_, _, parent)) => parent.push(SyntaxElement::Node(copy)),
                        None => return copy,
                    }
                }
            }
        }
    }
}

impl PartialEq for SyntaxNode {
    fn eq(&self, other: &Self) -> bool {
        let mut pairs = vec![(self, other)];
        while let Some((a, b)) = pairs.pop() {
            if a.kind != b.kind || a.range != b.range || a.children.len() != b.children.len() {
                return false;
            }
            for pair in a.children.iter().zip(&b.children) {
                match pair {
                    (SyntaxElement::Token(x), SyntaxElement::Token(y)) => {
                        if x != y {
                            return false;
                        }
                    }
                    (SyntaxElement::Node(x), SyntaxElement::Node(y)) => pairs.push((x, y)),
                    _ => return false,
                }
            }
        }
        true
    }
}

impl Eq for SyntaxNode {}

/// One step of a walk over a tree in source order.
enum Step<'a> {
    Enter(&'a SyntaxNode),
    Token(&'a SyntaxToken),
    Leave(&'a SyntaxNode),
}

/// A walk over a node and everything below it, in source order, as a loop.
struct Steps<'a> {
    root: Option<&'a SyntaxNode>,
    open: Vec<(&'a SyntaxNode, std::slice::Iter<'a, SyntaxElement>)>,
}

impl<'a> Iterator for Steps<'a> {
    type Item = Step<'a>;

    fn next(&mut self) -> Option<Step<'a>> {
        if let Some(root) = self.root.take() {
            self.open.push((root, root.children.iter()));
            return Some(Step::Enter(root));
        }
        let (node, rest) = self.open.last_mut()?;
        Some(match rest.next() {
            Some(SyntaxElement::Node(child)) => {
                self.open.push((child, child.children.iter()));
                Step::Enter(child)
            }
            Some(SyntaxElement::Token(t)) => Step::Token(t),
            None => {
                let node: &SyntaxNode = node;
                self.open.pop();
                Step::Leave(node)
            }
        })
    }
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

    fn steps(&self) -> Steps<'_> {
        Steps {
            root: Some(self),
            open: Vec::new(),
        }
    }

    /// The node's text, trivia included.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for step in self.steps() {
            if let Step::Token(t) = step {
                out.push_str(&t.text);
            }
        }
        out
    }

    /// Every token below this one, in source order.
    pub fn descendant_tokens(&self) -> Vec<&SyntaxToken> {
        self.steps()
            .filter_map(|step| match step {
                Step::Token(t) => Some(t),
                _ => None,
            })
            .collect()
    }

    /// Every node below this one, depth first, this one included.
    pub fn descendants(&self) -> Vec<&SyntaxNode> {
        self.steps()
            .filter_map(|step| match step {
                Step::Enter(n) => Some(n),
                _ => None,
            })
            .collect()
    }

    /// The deepest nesting at or below this node: the most nodes that
    /// [`SyntaxKind::nests`] on one path down from it, itself included. At most
    /// [`MAX_NESTING`] for a tree this crate returned.
    pub fn nesting_depth(&self) -> usize {
        let (mut depth, mut deepest) = (0usize, 0usize);
        for step in self.steps() {
            match step {
                Step::Enter(n) if n.kind.nests() => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                Step::Leave(n) if n.kind.nests() => depth -= 1,
                _ => {}
            }
        }
        deepest
    }

    /// The most ancestors any node at or below this one has, counting every kind of
    /// node. At most [`MAX_TREE_DEPTH`] for a tree this crate returned.
    pub fn tree_depth(&self) -> usize {
        let (mut depth, mut deepest) = (0usize, 0usize);
        for step in self.steps() {
            match step {
                Step::Enter(_) => {
                    deepest = deepest.max(depth);
                    depth += 1;
                }
                Step::Leave(_) => depth -= 1,
                Step::Token(_) => {}
            }
        }
        deepest
    }
}

impl fmt::Debug for SyntaxNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut depth = 0usize;
        for step in self.steps() {
            match step {
                Step::Enter(n) => {
                    writeln!(
                        f,
                        "{:indent$}{:?}@{}",
                        "",
                        n.kind,
                        n.range,
                        indent = depth * 2
                    )?;
                    depth += 1;
                }
                Step::Token(t) if !t.kind.is_trivia() => {
                    writeln!(f, "{:indent$}{:?}", "", t, indent = depth * 2)?
                }
                Step::Token(_) => {}
                Step::Leave(_) => depth -= 1,
            }
        }
        Ok(())
    }
}
/// Builds a tree from start, token and finish events. A checkpoint marks a place in
/// the open node so a node can be started there later, wrapping what was parsed since
/// (how a binary expression wraps its already-parsed left side).
///
/// It also keeps the count behind [`MAX_NESTING`]: how many open nodes nest, and how
/// far each finished child nests below itself, so the parser can ask before it opens
/// or wraps whether the result would still fit.
pub(crate) struct Builder {
    stack: Vec<Open>,
    /// How many of the open nodes nest.
    nesting: usize,
}

/// A node being built.
struct Open {
    kind: SyntaxKind,
    children: Vec<SyntaxElement>,
    /// For each child node that nests or holds one that does: its index among
    /// `children` and how many levels it is, itself included.
    heights: Vec<(usize, usize)>,
}

impl Open {
    fn new(kind: SyntaxKind) -> Self {
        Open {
            kind,
            children: Vec::new(),
            heights: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Checkpoint(usize);

impl Builder {
    /// A builder for a piece of code that already has `depth` levels of nesting
    /// around it (an interpolation inside text that is itself that deep).
    pub fn nested(depth: usize) -> Self {
        Builder {
            stack: Vec::new(),
            nesting: depth,
        }
    }

    pub fn start(&mut self, kind: SyntaxKind) {
        self.nesting += kind.nests() as usize;
        self.stack.push(Open::new(kind));
    }

    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint(self.stack.last().map_or(0, |open| open.children.len()))
    }

    pub fn start_at(&mut self, cp: Checkpoint, kind: SyntaxKind) {
        let parent = self.stack.last_mut().expect("an open node");
        let from = cp.0.min(parent.children.len());
        let children = parent.children.split_off(from);
        let first = parent.heights.partition_point(|&(i, _)| i < from);
        let heights = parent
            .heights
            .split_off(first)
            .into_iter()
            .map(|(i, h)| (i - from, h))
            .collect();
        self.nesting += kind.nests() as usize;
        self.stack.push(Open {
            kind,
            children,
            heights,
        });
    }

    /// How many of the open nodes nest: the nesting depth of the node being built.
    pub fn nesting(&self) -> usize {
        self.nesting
    }

    /// How many levels the children since `cp` are: what wrapping them in a node
    /// that nests would push one level deeper.
    pub fn height_since(&self, cp: Checkpoint) -> usize {
        self.stack.last().map_or(0, |open| {
            open.heights
                .iter()
                .rev()
                .take_while(|&&(i, _)| i >= cp.0)
                .map(|&(_, h)| h)
                .max()
                .unwrap_or(0)
        })
    }

    pub fn token(&mut self, token: SyntaxToken) {
        let open = self.stack.last_mut().expect("an open node");
        open.children.push(SyntaxElement::Token(token));
    }

    /// A child built by another parse (an interpolation's code, read where it
    /// stands), put in the open node as it is, with the levels it nests.
    pub fn element(&mut self, element: SyntaxElement) {
        let open = self.stack.last_mut().expect("an open node");
        if let SyntaxElement::Node(n) = &element {
            let height = n.nesting_depth();
            if height > 0 {
                open.heights.push((open.children.len(), height));
            }
        }
        open.children.push(element);
    }

    pub fn finish(&mut self, at: u32) {
        let open = self.stack.pop().expect("an open node");
        let nests = open.kind.nests() as usize;
        self.nesting -= nests;
        let height = nests + open.heights.iter().map(|&(_, h)| h).max().unwrap_or(0);
        let node = make(open.kind, open.children, at);
        if self.stack.is_empty() {
            self.stack.push(Open::new(SyntaxKind::SourceFile));
        }
        let parent = self.stack.last_mut().expect("a parent");
        if height > 0 {
            parent.heights.push((parent.children.len(), height));
        }
        parent.children.push(SyntaxElement::Node(node));
    }

    /// Close the root and return it.
    pub fn root(mut self, at: u32) -> SyntaxNode {
        while self.stack.len() > 1 {
            self.finish(at);
        }
        let open = self.stack.pop().expect("a root");
        make(open.kind, open.children, at)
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
