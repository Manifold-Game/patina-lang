//! Typed views over the syntax tree. Each wraps a node of one kind and finds its parts
//! by kind, so the checker reads `handler.params()` rather than walking children. They
//! hold no data of their own: the tree is the truth.

use crate::strings::{Sink, scan};
use crate::text::TextRange;
use crate::tree::{SyntaxKind as K, SyntaxNode, SyntaxToken};

macro_rules! view {
    ($name:ident, $kind:ident) => {
        #[derive(Clone, Copy, Debug)]
        pub struct $name<'a>(pub &'a SyntaxNode);
        impl<'a> $name<'a> {
            pub fn cast(node: &'a SyntaxNode) -> Option<Self> {
                (node.kind == K::$kind).then_some($name(node))
            }
            pub fn syntax(self) -> &'a SyntaxNode {
                self.0
            }
            pub fn range(self) -> TextRange {
                self.0.range
            }
        }
    };
}

view!(SourceFile, SourceFile);
view!(KindItem, KindItem);
view!(Modifier, Modifier);
view!(ContextBlock, ContextBlock);
view!(TriggerFamily, TriggerFamily);
view!(TriggerOption, TriggerOption);
view!(VarClause, VarClause);
view!(RangeType, RangeType);
view!(VarMember, VarMember);
view!(UpgradeMember, UpgradeMember);
view!(SettingMember, SettingMember);
view!(Handler, Handler);
view!(Param, Param);
view!(TypeRef, TypeRef);
view!(Block, Block);
view!(LetStmt, LetStmt);
view!(AssignStmt, AssignStmt);
view!(IfStmt, IfStmt);
view!(ReturnStmt, ReturnStmt);
view!(ExprStmt, ExprStmt);
view!(Arg, Arg);
view!(EnumItem, EnumItem);
view!(EnumCase, EnumCase);
view!(NeedsMember, NeedsMember);
view!(EventMember, EventMember);
view!(FnMember, FnMember);
view!(EmitStmt, EmitStmt);
view!(IfExpr, IfExpr);
view!(HostItem, HostItem);
view!(ImportItem, ImportItem);
view!(TypeAlias, TypeAlias);
view!(MatchExpr, MatchExpr);
view!(MatchArm, MatchArm);
view!(Pattern, Pattern);
view!(FailStmt, FailStmt);
view!(WhileStmt, WhileStmt);
view!(ForStmt, ForStmt);
view!(DeferStmt, DeferStmt);
view!(WaitExpr, WaitExpr);
view!(RaceArm, RaceArm);
view!(StructItem, StructItem);
view!(FieldMember, FieldMember);
view!(TraitItem, TraitItem);
view!(ExtendItem, ExtendItem);
view!(Mark, Mark);
view!(BreakStmt, BreakStmt);
view!(ContinueStmt, ContinueStmt);

fn name_token(node: &SyntaxNode) -> Option<&SyntaxToken> {
    node.node(K::Name).and_then(|n| n.token_kind(K::Ident))
}

/// Whether a declaration holds text the parser couldn't read: what it skipped to
/// the end of the line (`let open_for = 8 min`, `let pocket money = 5`). The
/// declaration is reported there; what it declares has no type the checker can
/// trust, so the checker gives it none and its uses say nothing more.
fn broken(node: &SyntaxNode) -> bool {
    node.nodes().any(|n| n.kind == K::Error)
}

/// The names a broken declaration ([`broken`]) may have meant: its name joined to
/// the words the parser skipped straight after it, before its `=` (`pocket_money`
/// and `pocketmoney` of `let pocket money = 5`, or of `let pocket-money = 5`).
/// Empty when no word follows the name.
fn meant_names(node: &SyntaxNode) -> Vec<String> {
    let Some(name) = name_token(node) else {
        return Vec::new();
    };
    let Some(skipped) = node.nodes().find(|n| n.kind == K::Error) else {
        return Vec::new();
    };
    // The skipped text must follow the name directly: a value's leftovers
    // (`8 min`) name nothing.
    let follows = node
        .tokens()
        .chain(node.nodes().flat_map(|n| n.tokens()))
        .filter(|t| !t.kind.is_trivia() && t.range.start > name.range.start)
        .min_by_key(|t| t.range.start)
        .is_some_and(|t| t.range.start >= skipped.range.start);
    if !follows {
        return Vec::new();
    }
    let mut words = vec![name.text.as_str()];
    for t in skipped.tokens().filter(|t| !t.kind.is_trivia()) {
        match t.kind {
            K::Ident => words.push(t.text.as_str()),
            K::Punct if matches!(t.text.as_str(), "-" | ".") => {}
            _ => break,
        }
    }
    if words.len() < 2 {
        return Vec::new();
    }
    vec![words.join("_"), words.concat()]
}

/// Whether an item's or member's words before its keyword hold `pub`, a
/// `deprecated("…")` among them read past [X6]. A host's modifiers are nodes of
/// their own ([`Modifier`]), so never among these tokens.
pub fn has_pub(node: &SyntaxNode) -> bool {
    let mut tokens = node.tokens().filter(|t| t.kind != K::Newline);
    while let Some(t) = tokens.next() {
        match t.text.as_str() {
            "pub" => return true,
            "deprecated" => {
                for t in tokens.by_ref() {
                    if t.text == ")" {
                        break;
                    }
                }
            }
            _ => return false,
        }
    }
    false
}

/// `deprecated("why")` before an item or a member: its words (none written: empty)
/// [X6; crossmod-1 I].
pub fn deprecation(node: &SyntaxNode) -> Option<String> {
    let mut tokens = node.tokens().filter(|t| t.kind != K::Newline);
    while let Some(t) = tokens.next() {
        match t.text.as_str() {
            "pub" => {}
            "deprecated" => {
                let mut why = String::new();
                for t in tokens.by_ref() {
                    if t.kind == K::Str {
                        why = string_value(t);
                    } else if t.text == ")" {
                        break;
                    }
                }
                return Some(why);
            }
            _ => return None,
        }
    }
    None
}

/// The marks written before an item or a member ([`Mark`]), in order: what an
/// interface says of it beyond its declaration (`@waits pub fn open()`).
pub fn marks(node: &SyntaxNode) -> impl Iterator<Item = Mark<'_>> {
    node.nodes().filter_map(Mark::cast)
}

impl<'a> Mark<'a> {
    /// The mark's word, without its `@` (`waits` of `@waits`).
    pub fn word(self) -> &'a str {
        self.0
            .token_kind(K::MarkWord)
            .map_or("", |t| t.text.trim_start_matches('@'))
    }

    /// What it names in its brackets, each as written with its spaces taken out, in
    /// order (`["count", "Entity.position"]` of `@reads(count, Entity.position)`);
    /// none for a mark with no brackets or empty ones.
    pub fn args(self) -> Vec<String> {
        let mut out = Vec::new();
        let mut arg = String::new();
        let mut depth = 0u32;
        for t in self.0.tokens().skip(1) {
            match t.text.as_str() {
                "(" if depth == 0 => depth = 1,
                ")" if depth == 1 => break,
                "," if depth == 1 => out.push(std::mem::take(&mut arg)),
                text => {
                    match text {
                        "(" => depth += 1,
                        ")" => depth -= 1,
                        _ => {}
                    }
                    arg.push_str(text);
                }
            }
        }
        if !arg.is_empty() || !out.is_empty() {
            out.push(arg);
        }
        out
    }

    /// Whether it has brackets (`@reads()`), empty or not.
    pub fn has_brackets(self) -> bool {
        self.0.token_text("(").is_some()
    }
}

impl<'a> SourceFile<'a> {
    /// The declarations of the host's kinds, in order, whatever their word: the
    /// host's surface profile says what each declares ([`KindItem::word`]).
    pub fn kind_items(self) -> impl Iterator<Item = KindItem<'a>> {
        self.0.nodes().filter_map(KindItem::cast)
    }
    pub fn enums(self) -> impl Iterator<Item = EnumItem<'a>> {
        self.0.nodes().filter_map(EnumItem::cast)
    }
    pub fn host_items(self) -> impl Iterator<Item = HostItem<'a>> {
        self.0.nodes().filter_map(HostItem::cast)
    }
    /// `import beltworks.Conveyor as Belt` [D6, X1].
    pub fn imports(self) -> impl Iterator<Item = ImportItem<'a>> {
        self.0.nodes().filter_map(ImportItem::cast)
    }
    pub fn structs(self) -> impl Iterator<Item = StructItem<'a>> {
        self.0.nodes().filter_map(StructItem::cast)
    }
    /// `pub type Critter = Entity with Stats, Brain` [F12].
    pub fn type_aliases(self) -> impl Iterator<Item = TypeAlias<'a>> {
        self.0.nodes().filter_map(TypeAlias::cast)
    }
    pub fn traits(self) -> impl Iterator<Item = TraitItem<'a>> {
        self.0.nodes().filter_map(TraitItem::cast)
    }
    pub fn extends(self) -> impl Iterator<Item = ExtendItem<'a>> {
        self.0.nodes().filter_map(ExtendItem::cast)
    }
    /// The functions written at the top of the file [D4], in order.
    pub fn top_fns(self) -> impl Iterator<Item = FnMember<'a>> {
        self.0.nodes().filter_map(FnMember::cast)
    }
    /// The constants written at the top of the file (`let`) [D4], in order.
    pub fn top_lets(self) -> impl Iterator<Item = SettingMember<'a>> {
        self.0.nodes().filter_map(SettingMember::cast)
    }
}

/// The trait names after a type's name, each with what qualifies it: `(Some(engine),
/// Motion)` of `: engine.Motion` [X1, X3].
fn trait_names_qualified(node: &SyntaxNode) -> Vec<(Option<&SyntaxToken>, &SyntaxToken)> {
    let mut out = Vec::new();
    let Some(l) = node.node(K::TraitList) else {
        return out;
    };
    let mut module = None;
    for n in l.nodes() {
        match n.kind {
            K::ModQualifier => module = n.token_kind(K::Ident),
            K::Name => {
                if let Some(t) = n.token_kind(K::Ident) {
                    out.push((module.take(), t));
                }
            }
            _ => {}
        }
    }
    out
}

/// The trait names after a type's name: `: Motion, Freezable` [X3].
fn trait_names(node: &SyntaxNode) -> Vec<&SyntaxToken> {
    node.node(K::TraitList)
        .map(|l| {
            l.nodes()
                .filter(|n| n.kind == K::Name)
                .filter_map(|n| n.token_kind(K::Ident))
                .collect()
        })
        .unwrap_or_default()
}

/// The functions among a node's children, as members.
fn fn_members(node: &SyntaxNode) -> impl Iterator<Item = Member<'_>> {
    node.nodes()
        .filter(|n| n.kind == K::FnMember)
        .map(|n| Member::Fn(FnMember(n)))
}

impl<'a> StructItem<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// The modifiers before `struct`: `unique` of `unique struct Ticket`
    /// [A6; lang-core-4].
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
    pub fn traits(self) -> Vec<&'a SyntaxToken> {
        trait_names(self.0)
    }
    /// [`Self::traits`], each with the word that qualifies it (`engine.Motion`).
    pub fn traits_qualified(self) -> Vec<(Option<&'a SyntaxToken>, &'a SyntaxToken)> {
        trait_names_qualified(self.0)
    }
    /// `struct Gather: QuestTask was Collect`: the names it had, newest first
    /// [Q7; versioning-1].
    pub fn was(self) -> Vec<&'a SyntaxToken> {
        was_names(self.0)
    }
    pub fn fields(self) -> impl Iterator<Item = FieldMember<'a>> {
        self.0.nodes().filter_map(FieldMember::cast)
    }
    /// Its functions, in order: what a function's `member_index` counts.
    pub fn members(self) -> impl Iterator<Item = Member<'a>> {
        fn_members(self.0)
    }
}

impl<'a> FieldMember<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    pub fn default(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// The modifiers before its name: `any` of `any requires_any: [ref Quest]`
    /// [Q39].
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
}

impl<'a> TraitItem<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// The modifiers before `trait`: `value` of `value trait Shape`.
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
    /// Whether it is written `value trait`: what holds it holds a struct's value,
    /// and structs offer it. Any other trait is a trait of things found in the
    /// world, which only units offer [`TRAIT_VALUE_WORD`].
    pub fn is_value(self) -> bool {
        self.modifiers().any(|m| m.is(TRAIT_VALUE_WORD))
    }
    pub fn fns(self) -> impl Iterator<Item = FnMember<'a>> {
        self.0.nodes().filter_map(FnMember::cast)
    }
    pub fn events(self) -> impl Iterator<Item = EventMember<'a>> {
        self.0.nodes().filter_map(EventMember::cast)
    }
}

impl<'a> ExtendItem<'a> {
    /// The type extended, as written: `[Motions]`, `[beltworks, Conveyor]`.
    pub fn path(self) -> Vec<&'a SyntaxToken> {
        self.0
            .nodes()
            .filter(|n| n.kind == K::Name)
            .filter_map(|n| n.token_kind(K::Ident))
            .collect()
    }
    pub fn traits(self) -> Vec<&'a SyntaxToken> {
        trait_names(self.0)
    }
    /// [`Self::traits`], each with the word that qualifies it (`engine.Motion`).
    pub fn traits_qualified(self) -> Vec<(Option<&'a SyntaxToken>, &'a SyntaxToken)> {
        trait_names_qualified(self.0)
    }
    pub fn members(self) -> impl Iterator<Item = Member<'a>> {
        fn_members(self.0)
    }
}

impl<'a> ImportItem<'a> {
    /// The words written after `import`: the mod, then its name.
    fn words(self) -> Vec<&'a SyntaxToken> {
        self.0
            .nodes()
            .filter(|n| n.kind == K::Name)
            .filter_map(|n| n.token_kind(K::Ident))
            .collect()
    }
    /// `beltworks` of `import beltworks.Conveyor`.
    pub fn module(self) -> Option<&'a SyntaxToken> {
        self.words().first().copied()
    }
    /// `Conveyor` of `import beltworks.Conveyor`.
    pub fn name(self) -> Option<&'a SyntaxToken> {
        (self.0.token_text(".").is_some())
            .then(|| self.words().get(1).copied())
            .flatten()
    }
    /// `Belt` of `import beltworks.Conveyor as Belt`.
    pub fn alias(self) -> Option<&'a SyntaxToken> {
        self.0.token_text("as")?;
        self.words().last().copied()
    }
    /// What this file calls it: the alias, else its name.
    pub fn called(self) -> Option<&'a SyntaxToken> {
        self.alias().or_else(|| self.name())
    }
}

impl<'a> TypeAlias<'a> {
    /// The name it gives: `Critter`.
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// The type it names: `Entity with Stats, Brain`.
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
}

impl<'a> MatchExpr<'a> {
    pub fn scrutinee(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    pub fn arms(self) -> impl Iterator<Item = MatchArm<'a>> {
        self.0.nodes().filter_map(MatchArm::cast)
    }
}

/// What a match arm gives: a value, a block, or a way out.
#[derive(Clone, Copy, Debug)]
pub enum ArmBody<'a> {
    Expr(Expr<'a>),
    Block(Block<'a>),
    Return(ReturnStmt<'a>),
    Fail(FailStmt<'a>),
    /// `continue`, after `??` or `=>` [M8].
    Continue(ContinueStmt<'a>),
    /// `break`, after `??` or `=>` [M8].
    Break(BreakStmt<'a>),
}

/// The way out a node is, when it is one: `return`, `fail`, `continue`, `break`.
fn exit_of(n: &SyntaxNode) -> Option<ArmBody<'_>> {
    match n.kind {
        K::ReturnStmt => Some(ArmBody::Return(ReturnStmt(n))),
        K::FailStmt => Some(ArmBody::Fail(FailStmt(n))),
        K::ContinueStmt => Some(ArmBody::Continue(ContinueStmt(n))),
        K::BreakStmt => Some(ArmBody::Break(BreakStmt(n))),
        _ => None,
    }
}

impl<'a> MatchArm<'a> {
    pub fn pattern(self) -> Option<Pattern<'a>> {
        self.0.nodes().find_map(Pattern::cast)
    }
    /// The condition after `where`, when the arm has one.
    pub fn guard(self) -> Option<Expr<'a>> {
        self.0
            .nodes()
            .find(|n| n.kind == K::Guard)
            .and_then(|g| g.nodes().find_map(Expr::cast))
    }
    /// The `where` keyword, when the arm has a guard.
    pub fn guard_node(self) -> Option<&'a SyntaxNode> {
        self.0.nodes().find(|n| n.kind == K::Guard)
    }
    pub fn body(self) -> Option<ArmBody<'a>> {
        self.0.nodes().find_map(|n| match n.kind {
            K::Block => Some(ArmBody::Block(Block(n))),
            _ => exit_of(n).or_else(|| Expr::cast(n).map(ArmBody::Expr)),
        })
    }
}

/// A pattern's shape.
#[derive(Clone, Copy, Debug)]
pub enum PatternKind<'a> {
    /// `.case`
    Case(&'a SyntaxToken),
    /// `name: Type`
    Typed(&'a SyntaxToken, Option<TypeRef<'a>>),
    /// A name the arm gives a case's value: `need` in `.too_poor(need)` (`_` too).
    Name(&'a SyntaxToken),
    /// A type and what it carries, with no name: `Entity with Effects` [F2].
    Type(TypeRef<'a>),
    /// A number or text: `3`, `"north"`; `neg` when it is written below zero (`-1`).
    Literal {
        neg: bool,
        token: &'a SyntaxToken,
    },
    /// `none`, `else`, `_`, `true`, `false`, a type or a name, alone at the top.
    Word(&'a SyntaxToken),
    Missing,
}

/// One value of a case in a pattern: `count: found` is the value labelled `count`,
/// named `found` in the arm; `_` skips it; `count: 1` is a value it must be.
#[derive(Clone, Copy, Debug)]
pub struct CaseValue<'a> {
    pub label: Option<&'a SyntaxToken>,
    pub pattern: Pattern<'a>,
}

impl<'a> CaseValue<'a> {
    /// The name the arm gives the value, when the pattern is a name alone (`_`
    /// included).
    pub fn name(self) -> Option<&'a SyntaxToken> {
        match self.pattern.kind() {
            PatternKind::Name(n) => Some(n),
            _ => None,
        }
    }
    /// `_`: the value is skipped.
    pub fn skipped(self) -> bool {
        self.name().is_some_and(|n| n.text == "_")
    }
}

impl<'a> Pattern<'a> {
    /// The values a case pattern names, when it has brackets: `.end(why)`. None for
    /// `.end` alone, which names none of them.
    pub fn case_values(self) -> Option<Vec<CaseValue<'a>>> {
        self.0.token_text("(")?;
        Some(
            self.0
                .nodes()
                .filter(|n| n.kind == K::CaseValue)
                .filter_map(|n| {
                    let pattern = n.nodes().find_map(Pattern::cast)?;
                    let label = n.node(K::Label).and_then(|l| l.token_kind(K::Ident));
                    Some(CaseValue { label, pattern })
                })
                .collect(),
        )
    }

    pub fn kind(self) -> PatternKind<'a> {
        if let Some(n) = self.0.node(K::Name).and_then(|n| n.token_kind(K::Ident)) {
            if self.0.token_text(".").is_some() {
                return PatternKind::Case(n);
            }
            if self.0.token_text(":").is_some() {
                return PatternKind::Typed(n, self.0.nodes().find_map(TypeRef::cast));
            }
            return PatternKind::Name(n);
        }
        if let Some(t) = self.0.nodes().find_map(TypeRef::cast) {
            return PatternKind::Type(t);
        }
        let mut tokens = self.0.tokens();
        match tokens.next() {
            Some(t) if t.text == "-" => match tokens.next() {
                Some(token) => PatternKind::Literal { neg: true, token },
                None => PatternKind::Missing,
            },
            Some(t) if matches!(t.kind, K::Int | K::Float | K::Str) => PatternKind::Literal {
                neg: false,
                token: t,
            },
            Some(t) => PatternKind::Word(t),
            None => PatternKind::Missing,
        }
    }
}

impl<'a> FailStmt<'a> {
    pub fn value(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

impl<'a> EnumItem<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// `pub enum`: other mods see it too [X4].
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    pub fn cases(self) -> impl Iterator<Item = EnumCase<'a>> {
        self.0.nodes().filter_map(EnumCase::cast)
    }
}

impl<'a> EnumCase<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// The values the case carries: `too_poor(need: int)` [A3].
    pub fn params(self) -> impl Iterator<Item = Param<'a>> {
        self.0
            .node(K::ParamList)
            .into_iter()
            .flat_map(|l| l.nodes().filter_map(Param::cast))
    }
    /// `rain was drizzle`: the names it had, newest first [O5; versioning-1].
    pub fn was(self) -> Vec<&'a SyntaxToken> {
        was_names(self.0)
    }
}

/// The names of a node's `was` clause, newest first.
fn was_names(node: &SyntaxNode) -> Vec<&SyntaxToken> {
    node.node(K::WasClause)
        .map(|w| w.nodes().filter_map(|n| n.token_kind(K::Ident)).collect())
        .unwrap_or_default()
}

/// What a host prelude item declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    Type,
    Fn,
    Let,
    /// `host set Brain.keep_awake: bool`: a value code sets and can't read
    /// [H7; creatures-1].
    Set,
    Event,
}

impl<'a> HostItem<'a> {
    pub fn kind(self) -> Option<HostKind> {
        Some(match self.0.tokens().nth(1)?.text.as_str() {
            "type" => HostKind::Type,
            "fn" => HostKind::Fn,
            "let" => HostKind::Let,
            "set" => HostKind::Set,
            "event" => HostKind::Event,
            _ => return None,
        })
    }
    /// The declared names in order: `[Player, tell]` for `Player.tell`, `[Item, asset,
    /// item]` for `Item: asset(item)`.
    pub fn names(self) -> Vec<&'a SyntaxToken> {
        self.0
            .nodes()
            .filter(|n| n.kind == K::Name)
            .filter_map(|n| n.token_kind(K::Ident))
            .collect()
    }
    /// Whether the name is on a receiver (`Player.tell`).
    pub fn has_receiver(self) -> bool {
        self.0.token_text(".").is_some()
    }
    pub fn params(self) -> impl Iterator<Item = Param<'a>> {
        self.0
            .node(K::ParamList)
            .into_iter()
            .flat_map(|l| l.nodes().filter_map(Param::cast))
    }
    /// The type of a `host let`, or the result of a `host fn`.
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast).or_else(|| {
            self.0
                .node(K::RetType)
                .and_then(|r| r.nodes().find_map(TypeRef::cast))
        })
    }
    /// What a `host fn` fails with: `fails BagFull` [A1].
    pub fn fails(self) -> Option<TypeRef<'a>> {
        self.0
            .node(K::FailsClause)
            .and_then(|r| r.nodes().find_map(TypeRef::cast))
    }
    /// Each permission node a call needs (`needs "item.give"`), and the parameter
    /// whose argument, when given, is what needs it (`when owner`) [FL C09], in
    /// the order written.
    pub fn needs(self) -> Vec<(String, Option<&'a SyntaxToken>)> {
        self.0
            .nodes()
            .filter(|n| n.kind == K::NeedsClause)
            .filter_map(|clause| {
                let node = clause
                    .node(K::Literal)
                    .and_then(|l| l.token_kind(K::Str))
                    .map(string_value)?;
                let when = clause.node(K::Name).and_then(|n| n.token_kind(K::Ident));
                Some((node, when))
            })
            .collect()
    }
    /// The host target, as written in its string.
    pub fn target(self) -> Option<String> {
        self.0
            .node(K::Literal)
            .and_then(|l| l.token_kind(K::Str))
            .map(string_value)
    }
    /// The doc comment: the `//` lines just above the item.
    pub fn doc(self) -> String {
        String::new()
    }
}

/// A member of a unit, in source order.
#[derive(Clone, Copy, Debug)]
pub enum Member<'a> {
    Var(VarMember<'a>),
    Setting(SettingMember<'a>),
    Handler(Handler<'a>),
    Needs(NeedsMember<'a>),
    Event(EventMember<'a>),
    Fn(FnMember<'a>),
    Upgrade(UpgradeMember<'a>),
}

impl<'a> Member<'a> {
    pub fn range(self) -> TextRange {
        match self {
            Member::Var(m) => m.range(),
            Member::Setting(m) => m.range(),
            Member::Handler(m) => m.range(),
            Member::Needs(m) => m.range(),
            Member::Event(m) => m.range(),
            Member::Fn(m) => m.range(),
            Member::Upgrade(m) => m.range(),
        }
    }
}

impl<'a> NeedsMember<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
}

impl<'a> EventMember<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// The values it carries: `by: Entity` of `event died(by: Entity)`.
    pub fn params(self) -> impl Iterator<Item = Param<'a>> {
        self.0
            .node(K::ParamList)
            .into_iter()
            .flat_map(|l| l.nodes().filter_map(Param::cast))
    }
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// The modifiers before `event`: `sync(owner)` of `sync(owner) event` [C9].
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
}

impl<'a> FnMember<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// `internal fn`: every unit of its mod may call it, and no other mod.
    pub fn internal(self) -> Option<&'a SyntaxToken> {
        self.0
            .tokens()
            .take_while(|t| t.text != "fn")
            .find(|t| t.kind == K::Ident && t.text == "internal")
    }
    pub fn is_internal(self) -> bool {
        self.internal().is_some()
    }
    pub fn keyword(self) -> Option<&'a SyntaxToken> {
        self.0.tokens().next()
    }
    pub fn params(self) -> impl Iterator<Item = Param<'a>> {
        self.0
            .node(K::ParamList)
            .into_iter()
            .flat_map(|l| l.nodes().filter_map(Param::cast))
    }
    pub fn ret(self) -> Option<TypeRef<'a>> {
        self.0
            .node(K::RetType)
            .and_then(|r| r.nodes().find_map(TypeRef::cast))
    }
    /// What it fails with: `fails AmountError`.
    pub fn fails(self) -> Option<TypeRef<'a>> {
        self.0
            .node(K::FailsClause)
            .and_then(|r| r.nodes().find_map(TypeRef::cast))
    }
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
    /// `acts` after its signature: it may change the world [Q5].
    pub fn acts(self) -> bool {
        self.0.node(K::ActsMark).is_some()
    }
    /// The `acts` word, when it has one.
    pub fn acts_range(self) -> Option<TextRange> {
        self.0.node(K::ActsMark).map(|n| n.range)
    }
    /// What its `///` lines say, joined, when the tree keeps them inside it (see
    /// [`doc_before`] for those its container holds).
    pub fn doc(self) -> Option<String> {
        let mut lines = Vec::new();
        for c in &self.0.children {
            match c {
                crate::tree::SyntaxElement::Token(t) if t.kind == K::Comment => {
                    if let Some(l) = t.text.strip_prefix("///") {
                        lines.push(l.trim().to_string());
                    }
                }
                crate::tree::SyntaxElement::Token(t)
                    if t.kind.is_trivia() || t.kind == K::Newline => {}
                _ => break,
            }
        }
        (!lines.is_empty()).then(|| lines.join(" "))
    }
    /// The value of a one-line function (`=> expr`).
    pub fn arrow_value(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

impl<'a> EmitStmt<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// The values it sends: `by` of `emit died(by)`.
    pub fn args(self) -> Vec<Arg<'a>> {
        self.0
            .node(K::ArgList)
            .map(|l| l.nodes().filter_map(Arg::cast).collect())
            .unwrap_or_default()
    }
}

impl<'a> IfExpr<'a> {
    pub fn cond(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    pub fn then_block(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
    pub fn else_branch(self) -> Option<ElseExpr<'a>> {
        let e = self.0.node(K::ElseBranch)?;
        e.nodes().find_map(|n| match n.kind {
            K::Block => Some(ElseExpr::Block(Block(n))),
            K::IfExpr => Some(ElseExpr::If(IfExpr(n))),
            _ => None,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ElseExpr<'a> {
    Block(Block<'a>),
    If(IfExpr<'a>),
}

/// How a [`KindItem`] is written after its word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemShape {
    /// `word Name: Traits { members }`.
    Body,
    /// `word for Type { members }`.
    For,
    /// `word Name in "folder/"`.
    InFolder,
    /// `word Name` alone.
    Bare,
}

impl<'a> KindItem<'a> {
    /// The word that says which of the host's kinds it declares: `component` of
    /// `pub client component Door { … }`.
    pub fn word(self) -> Option<&'a SyntaxToken> {
        self.0
            .tokens()
            .find(|t| t.kind == K::Ident && t.text != "pub" && t.text != "deprecated")
    }
    /// `pub`: dependents name it [X4].
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// The name it declares; none for the `for` shape.
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// How it is written ([`ItemShape`]).
    pub fn shape(self) -> ItemShape {
        if self.0.token_text("for").is_some() {
            ItemShape::For
        } else if self.0.token_text("in").is_some() {
            ItemShape::InFolder
        } else if self.0.token_text("{").is_some() {
            ItemShape::Body
        } else {
            ItemShape::Bare
        }
    }
    /// The modifiers before its word: `client` of `client component Lamp`.
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
    /// The type a `for` declaration is for: `Hinge` of `gizmo for Hinge`.
    pub fn target(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    /// The folder of an `in` declaration, as written (quotes included).
    pub fn folder(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Str)
    }
    pub fn traits(self) -> Vec<&'a SyntaxToken> {
        trait_names(self.0)
    }
    /// [`Self::traits`], each with the word that qualifies it (`engine.Motion`).
    pub fn traits_qualified(self) -> Vec<(Option<&'a SyntaxToken>, &'a SyntaxToken)> {
        trait_names_qualified(self.0)
    }
    /// Its members, in order: the checker says which its kind may have.
    pub fn members(self) -> impl Iterator<Item = Member<'a>> {
        members_of(self.0)
    }
}

/// The [`Modifier`]s among a node's children, in order.
/// The core's one modifier of a trait: `value trait Shape` declares a trait of
/// values, which structs offer and a parameter of which holds a struct's value.
pub const TRAIT_VALUE_WORD: &str = "value";

fn modifiers_of(node: &SyntaxNode) -> impl Iterator<Item = Modifier<'_>> {
    node.nodes().filter_map(Modifier::cast)
}

impl<'a> Modifier<'a> {
    /// Its word: `sync` of `sync(owner)`.
    pub fn word(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Ident)
    }
    /// The word in its brackets: `owner` of `sync(owner)`.
    pub fn arg(self) -> Option<&'a SyntaxToken> {
        self.0.tokens().filter(|t| t.kind == K::Ident).nth(1)
    }
    /// Whether its word is `word`.
    pub fn is(self, word: &str) -> bool {
        self.word().is_some_and(|t| t.text == word)
    }
}

impl<'a> ContextBlock<'a> {
    /// Its word: `server` of `server { … }`.
    pub fn keyword(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Ident)
    }
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
}

impl<'a> TriggerFamily<'a> {
    /// The family's word: `request` of `on request sell(…)`.
    pub fn word(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Ident)
    }
    /// The trigger's name: `sell` of `on request sell(…)`.
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
}

impl<'a> TriggerOption<'a> {
    /// The option's word: `chance` of `, chance: 0.05`.
    pub fn word(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Ident)
    }
    /// Its value: `0.05` of `, chance: 0.05`.
    pub fn value(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

impl<'a> VarClause<'a> {
    /// The clause's word: `merge` of `merge .mean`.
    pub fn word(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Ident)
    }
    /// The case it names: `mean` of `merge .mean`.
    pub fn case(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
}

/// A declaration's members, in order.
fn members_of(node: &SyntaxNode) -> impl Iterator<Item = Member<'_>> {
    node.nodes().filter_map(|n| match n.kind {
        K::VarMember => Some(Member::Var(VarMember(n))),
        K::SettingMember => Some(Member::Setting(SettingMember(n))),
        K::Handler => Some(Member::Handler(Handler(n))),
        K::NeedsMember => Some(Member::Needs(NeedsMember(n))),
        K::EventMember => Some(Member::Event(EventMember(n))),
        K::FnMember => Some(Member::Fn(FnMember(n))),
        K::UpgradeMember => Some(Member::Upgrade(UpgradeMember(n))),
        _ => None,
    })
}

impl<'a> RangeType<'a> {
    /// The low end: `0.0` of `0.0..0.2`.
    pub fn low(self) -> Option<Expr<'a>> {
        self.0.nodes().filter_map(Expr::cast).next()
    }
    /// The high end: `0.2` of `0.0..0.2`.
    pub fn high(self) -> Option<Expr<'a>> {
        self.0.nodes().filter_map(Expr::cast).nth(1)
    }
    /// The notches: `5` of `0..100 step 5` [E6].
    pub fn step(self) -> Option<Expr<'a>> {
        self.0.node(K::StepClause)?.nodes().find_map(Expr::cast)
    }
    /// The `step` word.
    pub fn step_keyword(self) -> Option<&'a SyntaxToken> {
        self.0.node(K::StepClause)?.token_text("step")
    }
}

impl<'a> VarMember<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// Whether the parser couldn't read all of it ([`broken`]).
    pub fn broken(self) -> bool {
        broken(self.0)
    }
    /// The names it may have meant, when its name was cut short ([`meant_names`]).
    pub fn meant_names(self) -> Vec<String> {
        meant_names(self.0)
    }
    /// `pub var load = 0`: other mods read it [C3, X4].
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// The modifiers before `var`: `sync(owner)` of `sync(owner) var` [C4].
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    pub fn init(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// The host's clauses after its value: `merge .mean` [items-1, R2].
    pub fn clauses(self) -> impl Iterator<Item = VarClause<'a>> {
        self.0.nodes().filter_map(VarClause::cast)
    }
    /// Its old names, newest first: `was items_on_belt` [O5].
    pub fn was(self) -> Vec<&'a SyntaxToken> {
        self.0
            .node(K::WasClause)
            .map(|w| w.nodes().filter_map(|n| n.token_kind(K::Ident)).collect())
            .unwrap_or_default()
    }
}

impl<'a> UpgradeMember<'a> {
    /// The name the old record goes by: `old` in `upgrade(old)`.
    pub fn old(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// The `upgrade` keyword, where its diagnostics point.
    pub fn keyword(self) -> Option<&'a SyntaxToken> {
        self.0.tokens().next()
    }
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
}

impl<'a> SettingMember<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// Whether the parser couldn't read all of it ([`broken`]).
    pub fn broken(self) -> bool {
        broken(self.0)
    }
    /// The names it may have meant, when its name was cut short ([`meant_names`]).
    pub fn meant_names(self) -> Vec<String> {
        meant_names(self.0)
    }
    /// `pub let speed = 2m/s`: other mods read it [X4].
    pub fn is_pub(self) -> bool {
        has_pub(self.0)
    }
    /// `internal let` at the top of a file, which the checker refuses [D4].
    pub fn internal(self) -> Option<&'a SyntaxToken> {
        self.0
            .tokens()
            .take_while(|t| t.text != "let")
            .find(|t| t.kind == K::Ident && t.text == "internal")
    }
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    pub fn init(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// Its old names, newest first: `let reach = 4m was range` [A1; the owner's
    /// decision, 2026-12-05].
    pub fn was(self) -> Vec<&'a SyntaxToken> {
        was_names(self.0)
    }
}

impl<'a> Handler<'a> {
    /// The event's words: `["use"]`, `["entity", "motion", "ended"]`.
    pub fn event(self) -> Vec<&'a SyntaxToken> {
        self.0
            .node(K::EventRef)
            .map(|n| n.tokens().filter(|t| t.kind == K::Ident).collect())
            .unwrap_or_default()
    }
    pub fn event_range(self) -> TextRange {
        self.0
            .node(K::EventRef)
            .or_else(|| self.0.node(K::TriggerFamily))
            .map_or(self.0.range, |n| n.range)
    }
    /// `request sell` of `on request sell(…)`: a trigger of one of the host's
    /// families [A7]. None for any other handler.
    pub fn family(self) -> Option<TriggerFamily<'a>> {
        self.0.nodes().find_map(TriggerFamily::cast)
    }
    pub fn params(self) -> impl Iterator<Item = Param<'a>> {
        self.0
            .node(K::ParamList)
            .into_iter()
            .flat_map(|l| l.nodes().filter_map(Param::cast))
    }
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
    /// How often an `on every` handler runs: the expression after `every` [T5].
    pub fn interval(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// `~` in `on every ~8min`: a chance every tick that averages the interval [B4].
    pub fn every_random(self) -> Option<&'a SyntaxToken> {
        self.0.token_text("~")
    }
    /// The host's options after an `every` interval: `, chance: 0.05` [B4].
    pub fn options(self) -> impl Iterator<Item = TriggerOption<'a>> {
        self.0.nodes().filter_map(TriggerOption::cast)
    }
    /// The first word: where a handler's header starts (its first modifier's, or
    /// `on`).
    pub fn keyword(self) -> Option<&'a SyntaxToken> {
        self.modifiers()
            .next()
            .and_then(Modifier::word)
            .or_else(|| self.0.token_text("on"))
    }
    /// The modifiers before `on`: `predicted` of `predicted on press(…)` [P2].
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
    /// The values written among its parameters: `on press(@game:cast)` [P1].
    pub fn args(self) -> impl Iterator<Item = Arg<'a>> {
        self.0
            .node(K::ParamList)
            .into_iter()
            .flat_map(|l| l.nodes().filter_map(Arg::cast))
    }
}

impl<'a> Param<'a> {
    /// Its name, which a call writes as its label.
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// The name its body reads when it is not the label: `length` of `for length:
    /// time` [C12].
    pub fn inner(self) -> Option<&'a SyntaxToken> {
        self.0
            .nodes()
            .filter(|n| n.kind == K::Name)
            .nth(1)
            .and_then(|n| n.token_kind(K::Ident))
    }
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    /// `look` before its type: `has_room_for(stack: look ItemStack)` [A6].
    pub fn look(self) -> Option<&'a SyntaxToken> {
        self.0.token_text("look")
    }
    /// The modifiers before an enum case's field: `sum` of `picked_up(kind:
    /// Item, sum amount: int)` [rung 13, E4]. A parameter's word before its name is
    /// its label ([`Self::inner`]), never a modifier.
    pub fn modifiers(self) -> impl Iterator<Item = Modifier<'a>> {
        modifiers_of(self.0)
    }
    /// Its default: `as: Style = .chat`.
    pub fn default(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// `..` before its type: it takes any number of values, given bare
    /// (`values: ..int`) [C12].
    pub fn rest(self) -> Option<&'a SyntaxToken> {
        self.0.token_text("..")
    }
}

impl<'a> TypeRef<'a> {
    /// The type's own name: `Conveyor` of `beltworks.Conveyor`; none for a list.
    pub fn name(self) -> Option<&'a SyntaxToken> {
        self.0.token_kind(K::Ident)
    }
    /// The mod a qualified type names first: `beltworks` of `beltworks.Conveyor` [X1].
    pub fn qualifier(self) -> Option<&'a SyntaxToken> {
        self.0.node(K::ModQualifier)?.token_kind(K::Ident)
    }
    /// What a list type holds: the `Item` of `[Item]` [T3]; a map's key type.
    pub fn item(self) -> Option<TypeRef<'a>> {
        self.0.token_text("[")?;
        self.0.nodes().find_map(TypeRef::cast)
    }
    /// Whether this is a list type, even one whose item could not be read. A map is
    /// not.
    pub fn is_list(self) -> bool {
        self.0.token_text("[").is_some() && !self.is_map()
    }
    /// Whether this is a map type: `[int: Listing]` [A5].
    pub fn is_map(self) -> bool {
        self.0.token_text("[").is_some() && self.0.token_text(":").is_some()
    }
    /// A map type's value type: the `Listing` of `[int: Listing]`.
    pub fn map_value(self) -> Option<TypeRef<'a>> {
        if !self.is_map() {
            return None;
        }
        self.0.nodes().filter_map(TypeRef::cast).nth(1)
    }
    pub fn optional(self) -> bool {
        self.0.token_text("?").is_some()
    }
    /// A range as the type: `0.0..0.2`, `0..100 step 5` [E6].
    pub fn range_type(self) -> Option<RangeType<'a>> {
        self.0.nodes().find_map(RangeType::cast)
    }
    /// Whether this is `ref T`: the id of a `T` record in the same data [Q6].
    pub fn is_ref(self) -> bool {
        self.0.node(K::RefMark).is_some()
    }
    /// The units a `with` clause names: `Player with CoinPurse`.
    /// The `with` list's units, each with the mod that qualifies it:
    /// `(Some(beltworks), Conveyor)` of `with beltworks.Conveyor` [X1].
    pub fn with_qualified(self) -> Vec<(Option<&'a SyntaxToken>, &'a SyntaxToken)> {
        let mut out = Vec::new();
        let Some(w) = self.0.node(K::WithClause) else {
            return out;
        };
        let mut module = None;
        for n in w.nodes() {
            match n.kind {
                K::ModQualifier => module = n.token_kind(K::Ident),
                K::Name => {
                    if let Some(t) = n.token_kind(K::Ident) {
                        out.push((module.take(), t));
                    }
                }
                _ => {}
            }
        }
        out
    }
    pub fn with(self) -> Vec<&'a SyntaxToken> {
        self.0
            .node(K::WithClause)
            .map(|w| {
                w.nodes()
                    .filter(|n| n.kind == K::Name)
                    .filter_map(|n| n.token_kind(K::Ident))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// A statement in a block.
#[derive(Clone, Copy, Debug)]
pub enum Stmt<'a> {
    Let(LetStmt<'a>),
    Assign(AssignStmt<'a>),
    If(IfStmt<'a>),
    Return(ReturnStmt<'a>),
    Expr(ExprStmt<'a>),
    Emit(EmitStmt<'a>),
    Fail(FailStmt<'a>),
    While(WhileStmt<'a>),
    For(ForStmt<'a>),
    Defer(DeferStmt<'a>),
    /// `server { … }`: a block in one of the host's contexts [P2].
    Context(ContextBlock<'a>),
    /// `break` [M8].
    Break(BreakStmt<'a>),
    /// `continue` [M8].
    Continue(ContinueStmt<'a>),
    /// A line the parser could not read (already reported).
    Error(&'a SyntaxNode),
}

impl<'a> Stmt<'a> {
    pub fn syntax(self) -> &'a SyntaxNode {
        match self {
            Stmt::Let(s) => s.0,
            Stmt::Assign(s) => s.0,
            Stmt::If(s) => s.0,
            Stmt::Return(s) => s.0,
            Stmt::Expr(s) => s.0,
            Stmt::Emit(s) => s.0,
            Stmt::Fail(s) => s.0,
            Stmt::While(s) => s.0,
            Stmt::For(s) => s.0,
            Stmt::Defer(s) => s.0,
            Stmt::Context(s) => s.0,
            Stmt::Break(s) => s.0,
            Stmt::Continue(s) => s.0,
            Stmt::Error(n) => n,
        }
    }
}

impl<'a> Block<'a> {
    pub fn stmts(self) -> impl Iterator<Item = Stmt<'a>> {
        self.0.nodes().filter_map(|n| match n.kind {
            K::LetStmt => Some(Stmt::Let(LetStmt(n))),
            K::AssignStmt => Some(Stmt::Assign(AssignStmt(n))),
            K::IfStmt => Some(Stmt::If(IfStmt(n))),
            K::ReturnStmt => Some(Stmt::Return(ReturnStmt(n))),
            K::ExprStmt => Some(Stmt::Expr(ExprStmt(n))),
            K::EmitStmt => Some(Stmt::Emit(EmitStmt(n))),
            K::FailStmt => Some(Stmt::Fail(FailStmt(n))),
            K::WhileStmt => Some(Stmt::While(WhileStmt(n))),
            K::ForStmt => Some(Stmt::For(ForStmt(n))),
            K::DeferStmt => Some(Stmt::Defer(DeferStmt(n))),
            K::ContextBlock => Some(Stmt::Context(ContextBlock(n))),
            K::BreakStmt => Some(Stmt::Break(BreakStmt(n))),
            K::ContinueStmt => Some(Stmt::Continue(ContinueStmt(n))),
            K::Error => Some(Stmt::Error(n)),
            _ => None,
        })
    }
}

impl<'a> LetStmt<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// Whether the parser couldn't read all of it ([`broken`]).
    pub fn broken(self) -> bool {
        broken(self.0)
    }
    /// The names it may have meant, when its name was cut short ([`meant_names`]).
    pub fn meant_names(self) -> Vec<String> {
        meant_names(self.0)
    }
    /// `let` or `var`.
    pub fn keyword(self) -> &'a str {
        self.0.tokens().next().map_or("let", |t| t.text.as_str())
    }
    pub fn ty(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    pub fn init(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

impl<'a> AssignStmt<'a> {
    pub fn place(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    pub fn op(self) -> Option<&'a SyntaxToken> {
        self.0
            .tokens()
            .find(|t| matches!(t.text.as_str(), "=" | "+=" | "-=" | "*=" | "/="))
    }
    pub fn value(self) -> Option<Expr<'a>> {
        self.0.nodes().filter_map(Expr::cast).nth(1)
    }
}

impl<'a> IfStmt<'a> {
    pub fn cond(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// `if let name = value`: the name and the value.
    pub fn let_binding(self) -> Option<(Option<&'a SyntaxToken>, Option<Expr<'a>>)> {
        let b = self.0.node(K::IfLet)?;
        Some((name_token(b), b.nodes().find_map(Expr::cast)))
    }
    /// `if mod beltworks`: the optional dependency's id as written (`_` for `-`)
    /// [X5; crossmod-1 O].
    pub fn if_mod(self) -> Option<&'a SyntaxToken> {
        // After the word `mod`, itself a name.
        self.0
            .node(K::IfMod)?
            .tokens()
            .filter(|t| t.kind == K::Ident)
            .nth(1)
    }
    /// The type `if let name: Type = value` narrows to [F2].
    pub fn let_type(self) -> Option<TypeRef<'a>> {
        self.0.node(K::IfLet)?.nodes().find_map(TypeRef::cast)
    }
    pub fn then_block(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
    /// The `else` branch: a block or another `if`.
    pub fn else_branch(self) -> Option<Else<'a>> {
        let e = self.0.node(K::ElseBranch)?;
        e.nodes().find_map(|n| match n.kind {
            K::Block => Some(Else::Block(Block(n))),
            K::IfStmt => Some(Else::If(IfStmt(n))),
            _ => None,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Else<'a> {
    Block(Block<'a>),
    If(IfStmt<'a>),
}

impl<'a> ReturnStmt<'a> {
    pub fn value(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

impl<'a> ExprStmt<'a> {
    pub fn expr(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

/// An expression node.
#[derive(Clone, Copy, Debug)]
pub struct Expr<'a>(pub &'a SyntaxNode);

#[derive(Clone, Debug)]
pub enum ExprKind<'a> {
    Literal(&'a SyntaxToken),
    Name(&'a SyntaxToken),
    Paren(Option<Expr<'a>>),
    Prefix {
        op: &'a SyntaxToken,
        operand: Option<Expr<'a>>,
    },
    Binary {
        lhs: Option<Expr<'a>>,
        op: &'a SyntaxToken,
        rhs: Option<Expr<'a>>,
    },
    Field {
        base: Option<Expr<'a>>,
        name: Option<&'a SyntaxToken>,
    },
    /// `entity.Freezable?`: the thing of that kind on the entity, or none
    /// [C2, X3; crossmod-1 T].
    Asked {
        base: Option<Expr<'a>>,
        name: Option<&'a SyntaxToken>,
    },
    Call {
        callee: Option<Expr<'a>>,
        args: Vec<Arg<'a>>,
    },
    If(IfExpr<'a>),
    /// `try call`.
    Try(Option<Expr<'a>>),
    /// `a ?? return` or `a ?? fail .x`: the way out in place of a value.
    OrExit {
        lhs: Option<Expr<'a>>,
        op: &'a SyntaxToken,
        exit: ArmBody<'a>,
    },
    Match(MatchExpr<'a>),
    /// `.case`, its enum from the context.
    DotCase(Option<&'a SyntaxToken>),
    /// `wait …` [M2, O4].
    Wait(WaitExpr<'a>),
    /// `start f()` [M3].
    Start(Option<Expr<'a>>),
    /// `[a, b]`.
    List(Vec<Expr<'a>>),
    /// `x?.name` [F1].
    OptField {
        base: Option<Expr<'a>>,
        name: Option<&'a SyntaxToken>,
    },
    /// `foe => foe.Health.current`: the parameters' names and what it gives [T2].
    Closure {
        params: Vec<&'a SyntaxToken>,
        body: Option<Expr<'a>>,
    },
    /// `listings[id]`, `scores[team, or: 0]`: the value indexed, and what is in the
    /// brackets [A5].
    Index {
        base: Option<Expr<'a>>,
        args: Vec<Arg<'a>>,
    },
    /// `[:]`, `[1: a, 2: b]`: a map written out, each key with its value [A5].
    Map(Vec<(Expr<'a>, Option<Expr<'a>>)>),
    /// Text with `{…}` in it, its code in the tree [C11; FL C33]. Text with none is a
    /// [`ExprKind::Literal`] of a `Str` token.
    Text(TextLit<'a>),
    /// Broken beyond reading (already reported).
    Missing,
}

impl<'a> Expr<'a> {
    pub fn cast(node: &'a SyntaxNode) -> Option<Self> {
        matches!(
            node.kind,
            K::Literal
                | K::NameRef
                | K::ParenExpr
                | K::PrefixExpr
                | K::BinaryExpr
                | K::FieldExpr
                | K::CallExpr
                | K::IfExpr
                | K::TryExpr
                | K::MatchExpr
                | K::DotCase
                | K::WaitExpr
                | K::StartExpr
                | K::ListExpr
                | K::OptFieldExpr
                | K::ClosureExpr
                | K::IndexExpr
                | K::MapExpr
                | K::Text
        )
        .then_some(Expr(node))
    }

    pub fn range(self) -> TextRange {
        self.0.range
    }

    pub fn kind(self) -> ExprKind<'a> {
        let n = self.0;
        let sub = || n.nodes().filter_map(Expr::cast);
        match n.kind {
            K::Literal => n
                .tokens()
                .next()
                .map_or(ExprKind::Missing, ExprKind::Literal),
            K::NameRef => n.tokens().next().map_or(ExprKind::Missing, ExprKind::Name),
            K::Text => ExprKind::Text(TextLit(n)),
            K::ParenExpr => ExprKind::Paren(sub().next()),
            K::PrefixExpr => match n.tokens().next() {
                Some(op) => ExprKind::Prefix {
                    op,
                    operand: sub().next(),
                },
                None => ExprKind::Missing,
            },
            K::BinaryExpr => {
                let mut it = sub();
                let lhs = it.next();
                let rhs = it.next();
                let exit = n.nodes().find_map(exit_of);
                match (n.tokens().next(), exit) {
                    (Some(op), Some(exit)) => ExprKind::OrExit { lhs, op, exit },
                    (Some(op), None) => ExprKind::Binary { lhs, op, rhs },
                    (None, _) => ExprKind::Missing,
                }
            }
            K::TryExpr => ExprKind::Try(sub().next()),
            K::MatchExpr => ExprKind::Match(MatchExpr(n)),
            K::DotCase => ExprKind::DotCase(n.node(K::NameRef).and_then(|x| x.tokens().next())),
            K::FieldExpr => {
                // The name is the node after the `.`; the base may be a name too.
                let mut after_dot = false;
                let mut name = None;
                for c in &n.children {
                    match c {
                        crate::tree::SyntaxElement::Token(t) if t.text == "." => after_dot = true,
                        crate::tree::SyntaxElement::Node(x)
                            if after_dot && x.kind == K::NameRef =>
                        {
                            name = x.tokens().next();
                            break;
                        }
                        _ => {}
                    }
                }
                if n.tokens().any(|t| t.text == "?") {
                    ExprKind::Asked {
                        base: sub().next(),
                        name,
                    }
                } else {
                    ExprKind::Field {
                        base: sub().next(),
                        name,
                    }
                }
            }
            K::CallExpr => ExprKind::Call {
                callee: sub().next(),
                args: n
                    .node(K::ArgList)
                    .map(|l| l.nodes().filter_map(Arg::cast).collect())
                    .unwrap_or_default(),
            },
            K::IfExpr => ExprKind::If(IfExpr(n)),
            K::WaitExpr => ExprKind::Wait(WaitExpr(n)),
            K::StartExpr => ExprKind::Start(sub().next()),
            K::ListExpr => ExprKind::List(sub().collect()),
            K::OptFieldExpr => {
                let mut after = false;
                let mut name = None;
                for c in &n.children {
                    match c {
                        crate::tree::SyntaxElement::Token(t) if t.text == "?." => after = true,
                        crate::tree::SyntaxElement::Node(x) if after && x.kind == K::NameRef => {
                            name = x.tokens().next();
                            break;
                        }
                        _ => {}
                    }
                }
                ExprKind::OptField {
                    base: sub().next(),
                    name,
                }
            }
            K::ClosureExpr => ExprKind::Closure {
                params: n
                    .nodes()
                    .filter(|x| x.kind == K::Param)
                    .filter_map(|x| x.tokens().find(|t| t.kind == K::Ident))
                    .collect(),
                body: sub().next(),
            },
            K::IndexExpr => ExprKind::Index {
                base: sub().next(),
                args: n
                    .node(K::ArgList)
                    .map(|l| l.nodes().filter_map(Arg::cast).collect())
                    .unwrap_or_default(),
            },
            K::MapExpr => {
                let mut entries = Vec::new();
                let mut it = sub();
                while let Some(key) = it.next() {
                    entries.push((key, it.next()));
                }
                ExprKind::Map(entries)
            }
            _ => ExprKind::Missing,
        }
    }
}

impl<'a> Arg<'a> {
    pub fn label(self) -> Option<&'a SyntaxToken> {
        self.0.node(K::Label).and_then(|l| l.tokens().next())
    }
    pub fn value(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
}

/// The value of a string literal token: quotes removed, escapes applied
/// (`\n`, `\t`, `\"`, `\\`, `\{`, `\}`, `\u{…}`). An interpolation is kept as written,
/// braces included: this is for text that cannot interpolate (a host target, a
/// constant). Text that can goes through [`string_parts`].
///
/// A wrong escape is the parser's error; here it is the character after the `\`.
pub fn string_value(token: &SyntaxToken) -> String {
    struct Value<'a> {
        literal: &'a str,
        out: String,
    }
    impl Sink for Value<'_> {
        fn text(&mut self, ch: char) {
            self.out.push(ch);
        }
        fn interpolation(&mut self, open: usize, close: usize) {
            self.out.push_str(&self.literal[open..=close]);
        }
    }
    let mut value = Value {
        literal: &token.text,
        out: String::new(),
    };
    if token.text.starts_with('"') {
        scan(&token.text, &mut value);
    }
    value.out
}

/// Text with `{…}` in it, where a value stands: a [`K::Text`] node [C11; FL C33].
#[derive(Clone, Copy, Debug)]
pub struct TextLit<'a>(pub &'a SyntaxNode);

/// One piece of a [`TextLit`], in order.
#[derive(Clone, Debug)]
pub enum TextPart<'a> {
    /// Text as it will be shown: escapes applied.
    Lit(String),
    /// A `{…}`: where its code is (between the braces), and the code when it reads as
    /// an expression (`{}` and broken code have none; the parser said why).
    Interp {
        range: TextRange,
        value: Option<Expr<'a>>,
    },
}

impl<'a> TextLit<'a> {
    pub fn range(self) -> TextRange {
        self.0.range
    }

    /// The literal as the one `Str` token it was written as, for what reads a literal
    /// whole: its value as written, whether it is fixed text.
    pub fn token(self) -> SyntaxToken {
        SyntaxToken {
            kind: K::Str,
            range: self.0.range,
            text: self.0.text(),
        }
    }

    /// Its pieces: the text with escapes applied, read as [`string_parts`] reads it,
    /// and each `{…}` with its code from the tree.
    pub fn parts(self) -> Vec<TextPart<'a>> {
        let token = self.token();
        let mut interps = self.0.nodes().filter(|n| n.kind == K::Interp);
        string_parts(&token)
            .into_iter()
            .map(|p| match p {
                StrPart::Text(s) => TextPart::Lit(s),
                StrPart::Interp { range, .. } => TextPart::Interp {
                    range,
                    value: interps.next().and_then(|n| n.nodes().find_map(Expr::cast)),
                },
            })
            .collect()
    }
}

/// One piece of a text literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StrPart<'a> {
    /// Text as it will be shown: escapes applied.
    Text(String),
    /// The inside of a `{…}`: its source and where that is in the file. Where a value
    /// stands, the tree holds it parsed ([`TextLit::parts`]).
    Interp { range: TextRange, src: &'a str },
}

/// The pieces of a text literal, in order: the lexer's own reading of it, so the
/// checker and the lexer cannot disagree about escapes or about where a `{…}` ends.
///
/// An interpolation ends at the `}` that balances its `{`; braces and quotes inside a
/// literal nested in it do not count. `{}` gives an `Interp` with an empty `src`. A `}`
/// with no `{` before it is text.
pub fn string_parts(token: &SyntaxToken) -> Vec<StrPart<'_>> {
    struct Parts<'a> {
        token: &'a SyntaxToken,
        text: String,
        out: Vec<StrPart<'a>>,
    }
    impl Parts<'_> {
        fn flush(&mut self) {
            if !self.text.is_empty() {
                self.out.push(StrPart::Text(std::mem::take(&mut self.text)));
            }
        }
    }
    impl Sink for Parts<'_> {
        fn text(&mut self, ch: char) {
            self.text.push(ch);
        }
        fn interpolation(&mut self, open: usize, close: usize) {
            self.flush();
            let start = self.token.range.start;
            self.out.push(StrPart::Interp {
                range: TextRange::new(start + open as u32 + 1, start + close as u32),
                src: &self.token.text[open + 1..close],
            });
        }
    }
    let mut parts = Parts {
        token,
        text: String::new(),
        out: Vec::new(),
    };
    if token.text.starts_with('"') {
        scan(&token.text, &mut parts);
    }
    parts.flush();
    parts.out
}

impl<'a> WhileStmt<'a> {
    pub fn cond(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
}

impl<'a> ForStmt<'a> {
    pub fn name(self) -> Option<&'a SyntaxToken> {
        name_token(self.0)
    }
    /// The second name of `for id, listing in listings`: a map's value [A5].
    pub fn value_name(self) -> Option<&'a SyntaxToken> {
        self.0
            .nodes()
            .filter(|n| n.kind == K::Name)
            .nth(1)
            .and_then(|n| n.token_kind(K::Ident))
    }
    /// The type after the loop's name, `Entity with Effects` of `for foe: Entity with
    /// Effects in entities`: the loop runs for the items that match [M8].
    pub fn filter(self) -> Option<TypeRef<'a>> {
        self.0.nodes().find_map(TypeRef::cast)
    }
    pub fn list(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
}

impl<'a> DeferStmt<'a> {
    pub fn body(self) -> Option<Block<'a>> {
        self.0.nodes().find_map(Block::cast)
    }
}

/// What a `wait` waits for.
#[derive(Clone, Debug)]
pub enum WaitKind<'a> {
    /// `wait 7s`, or `wait call()`.
    For(Option<Expr<'a>>),
    /// `wait until c`.
    Until(Option<Expr<'a>>),
    /// `wait first { … }`.
    First(Vec<RaceArm<'a>>),
}

impl<'a> WaitExpr<'a> {
    pub fn keyword(self) -> Option<&'a SyntaxToken> {
        self.0.tokens().next()
    }
    pub fn kind(self) -> WaitKind<'a> {
        let second = self.0.tokens().nth(1).map(|t| t.text.as_str());
        let first_expr = self.0.nodes().find_map(Expr::cast);
        match second {
            Some("until") => WaitKind::Until(first_expr),
            Some("first") => WaitKind::First(self.0.nodes().filter_map(RaceArm::cast).collect()),
            _ => WaitKind::For(first_expr),
        }
    }
    /// The `at_most:` limit.
    pub fn at_most(self) -> Option<Expr<'a>> {
        self.0.node(K::Label)?;
        self.0.nodes().filter_map(Expr::cast).last()
    }
}

impl<'a> RaceArm<'a> {
    /// `until c => …`.
    pub fn is_until(self) -> bool {
        self.0.tokens().next().is_some_and(|t| t.text == "until")
    }
    /// What the arm waits for.
    pub fn trigger(self) -> Option<Expr<'a>> {
        self.0.nodes().find_map(Expr::cast)
    }
    /// What it gives: a block or a value.
    pub fn body(self) -> Option<ArmBody<'a>> {
        let mut seen_arrow = false;
        for c in &self.0.children {
            match c {
                crate::tree::SyntaxElement::Token(t) if t.text == "=>" => seen_arrow = true,
                crate::tree::SyntaxElement::Node(n) if seen_arrow => {
                    if n.kind == K::Block {
                        return Some(ArmBody::Block(Block(n)));
                    }
                    if let Some(e) = Expr::cast(n) {
                        return Some(ArmBody::Expr(e));
                    }
                }
                _ => {}
            }
        }
        None
    }
}

/// The `///` lines written right above `node` among `container`'s children (with
/// only spaces and line ends between), joined; or those inside `node` itself.
pub fn doc_before(container: &SyntaxNode, node: &SyntaxNode) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    for c in &container.children {
        match c {
            crate::tree::SyntaxElement::Node(n) if std::ptr::eq(n, node) => {
                if lines.is_empty() {
                    return FnMember(node).doc();
                }
                return Some(lines.join(" "));
            }
            crate::tree::SyntaxElement::Token(t) if t.kind == K::Comment => {
                match t.text.strip_prefix("///") {
                    Some(l) => lines.push(l.trim().to_string()),
                    None => lines.clear(),
                }
            }
            crate::tree::SyntaxElement::Token(t) if t.kind.is_trivia() || t.kind == K::Newline => {}
            _ => lines.clear(),
        }
    }
    None
}
