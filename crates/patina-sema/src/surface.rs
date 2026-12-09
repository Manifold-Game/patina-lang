//! The host's words, read through its surface profile ([`SurfaceProfile`]).
//!
//! The parser reads a host's declarations, modifiers, context blocks, trigger
//! families, trigger options and var clauses by their shape and knows none of their
//! words. This module is where the checker learns what each word is: which class of
//! declaration `component` makes, which modifier class `sync(owner)` is and who it
//! reaches, which context `server { }` runs in. [`check`] says, once per file, where
//! a word is one the host doesn't list or stands where its profile doesn't allow it;
//! everything else asks [`Words`] and finds the host's meaning, never its spelling.

pub use patina_host::surface::{
    ContextDecl, HandlerFormClass, KindClass, KindDecl, KindHears, KindShape, ModifierClass,
    ModifierTarget, SideRole, SurfaceProfile, TriggerClass, TriggerOptionClass, VarClauseClass,
};
use patina_syntax::ast::{self, ItemShape};
use patina_syntax::{SyntaxKind as K, SyntaxNode, SyntaxToken, TextRange};

use crate::diag::Diagnostic;
use crate::kinds::KindId;

/// The code of a host word the profile doesn't list, or one where its profile
/// doesn't allow it: to the writer it is a syntax error, as it was when the parser
/// knew the words.
const NOT_PATINA: &str = patina_syntax::NOT_PATINA;

/// A replicate modifier as written (`sync`, `sync(owner)`): who a var's value, or an
/// event's raises, reach [C4, C9].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplicateSpec {
    pub range: TextRange,
    /// `None` for no word in brackets; the meaning the profile gives a listed word
    /// (`owner`, `viewers`), else the word as written (a unit's name).
    pub audience: Option<String>,
}

/// The checker's view of a host's surface profile: what the host's words mean.
#[derive(Clone, Copy, Debug)]
pub struct Words<'p>(pub &'p SurfaceProfile);

impl<'p> Words<'p> {
    /// The class of declaration an item's word makes, if the host lists the word.
    pub fn class_of(self, item: ast::KindItem<'_>) -> Option<KindClass> {
        Some(self.0.kind(&item.word()?.text)?.class)
    }

    /// The kind an item's word declares, if the host lists the word.
    pub fn kind_of(self, item: ast::KindItem<'_>) -> Option<KindId> {
        KindId::of(self.0, &item.word()?.text)
    }

    /// The first kind the profile declares of `class`, in its words' order.
    pub fn first_of(self, class: KindClass) -> Option<KindId> {
        self.0
            .kinds
            .iter()
            .find(|(_, k)| k.class == class)
            .and_then(|(w, _)| KindId::of(self.0, w))
    }

    /// What the profile declares of kind `id`.
    pub fn kind_decl(self, id: KindId) -> Option<&'p KindDecl> {
        self.0.kind(id.word(self.0)?)
    }

    /// The role of the side a kind's code runs on: its declared side's, else the
    /// authority's.
    pub fn kind_side(self, id: KindId) -> SideRole {
        self.kind_decl(id)
            .and_then(|k| self.0.side(k.side.as_deref()?))
            .map_or(SideRole::Authority, |s| s.role)
    }

    /// The file's declarations of kind `id`, in order.
    pub fn items_of<'a>(
        self,
        sf: ast::SourceFile<'a>,
        id: KindId,
    ) -> impl Iterator<Item = ast::KindItem<'a>> + use<'a, 'p> {
        sf.kind_items()
            .filter(move |k| self.kind_of(*k) == Some(id))
    }

    /// The file's declarations of `class`, in order, whatever their words.
    pub fn items<'a>(
        self,
        sf: ast::SourceFile<'a>,
        class: KindClass,
    ) -> impl Iterator<Item = ast::KindItem<'a>> + use<'a, 'p> {
        sf.kind_items()
            .filter(move |k| self.class_of(*k) == Some(class))
    }

    /// The modifier of `class` among `mods`, if one is written.
    pub fn modifier<'a>(
        self,
        mods: impl IntoIterator<Item = ast::Modifier<'a>>,
        class: ModifierClass,
    ) -> Option<ast::Modifier<'a>> {
        mods.into_iter().find(|m| {
            m.word()
                .and_then(|w| self.0.modifier(&w.text))
                .is_some_and(|d| d.class == class)
        })
    }

    /// The word of the modifier of `class` among `mods`: where a diagnostic about
    /// it points.
    pub fn marked<'a>(
        self,
        mods: impl IntoIterator<Item = ast::Modifier<'a>>,
        class: ModifierClass,
    ) -> Option<&'a SyntaxToken> {
        self.modifier(mods, class).and_then(ast::Modifier::word)
    }

    /// The side modifier among `mods` that puts code on a side of `role`
    /// (`client` of `client component`, a [`SideRole::Local`] side).
    pub fn side<'a>(
        self,
        mods: impl IntoIterator<Item = ast::Modifier<'a>>,
        role: SideRole,
    ) -> Option<&'a SyntaxToken> {
        mods.into_iter().find_map(|m| {
            let word = m.word()?;
            let decl = self.0.modifier(&word.text)?;
            let side = self.0.side(decl.side.as_deref()?)?;
            (decl.class == ModifierClass::Side && side.role == role).then_some(word)
        })
    }

    /// The replicate modifier among `mods` (`sync(owner)`), and who it reaches.
    pub fn replicate<'a>(
        self,
        mods: impl IntoIterator<Item = ast::Modifier<'a>>,
    ) -> Option<ReplicateSpec> {
        let m = self.modifier(mods, ModifierClass::Replicate)?;
        let decl = self.0.modifier(&m.word()?.text)?;
        let audience = m.arg().map(|a| {
            decl.arg
                .as_ref()
                .and_then(|arg| arg.words.get(&a.text))
                .cloned()
                .unwrap_or_else(|| a.text.clone())
        });
        Some(ReplicateSpec {
            range: m.range(),
            audience,
        })
    }

    /// The name of a handler's trigger of a call family: `sell` of `on request
    /// sell(…)` [A7].
    pub fn call_name<'a>(self, h: ast::Handler<'a>) -> Option<&'a SyntaxToken> {
        let family = h.family()?;
        let decl = self.0.trigger_families.get(&family.word()?.text)?;
        (decl.class == TriggerClass::Call)
            .then(|| family.name())
            .flatten()
    }

    /// A handler's trigger option of `class`: `, chance: 0.05` [B4].
    pub fn option<'a>(
        self,
        h: ast::Handler<'a>,
        class: TriggerOptionClass,
    ) -> Option<ast::TriggerOption<'a>> {
        h.options().find(|o| {
            o.word()
                .and_then(|w| self.0.trigger_options.get(&w.text))
                .is_some_and(|d| d.class == class)
        })
    }

    /// The chance of `on every 20t, chance: 0.05` [B4].
    pub fn chance<'a>(self, h: ast::Handler<'a>) -> Option<ast::Expr<'a>> {
        self.option(h, TriggerOptionClass::Chance)?.value()
    }

    /// A var's clause of `class`: `merge .mean` [items-1, R2].
    pub fn clause<'a>(
        self,
        v: ast::VarMember<'a>,
        class: VarClauseClass,
    ) -> Option<ast::VarClause<'a>> {
        v.clauses().find(|c| {
            c.word()
                .and_then(|w| self.0.var_clauses.get(&w.text))
                .is_some_and(|d| d.class == class)
        })
    }

    /// What a context block's word names: `server` of `server { }`.
    pub fn context(self, c: ast::ContextBlock<'_>) -> Option<&'p ContextDecl> {
        self.0.contexts.get(&c.keyword()?.text)
    }

    /// The word the host writes for a role in its messages (`declaration`:
    /// `component`), else `default`.
    pub fn word(self, role: &str, default: &'p str) -> &'p str {
        self.0.word(role, default)
    }

    /// The noun a message says for one of the host's things: the profile's word for
    /// `role`, else the core's own neutral noun ([`NOUNS`]). `holder` reads
    /// `component` on Manifold, `unit` on a host that doesn't say.
    pub fn noun(self, role: &str) -> &'p str {
        let neutral = NOUNS
            .iter()
            .find(|(r, _)| *r == role)
            .map_or("thing", |(_, n)| *n);
        self.0.word(role, neutral)
    }

    /// A phrase a message says in the host's words beyond a noun ([`PHRASES`]): the
    /// profile's phrase for `role`, else the core's neutral one, made of the host's
    /// own nouns: "a node without one" on a host whose carrier is a `node`.
    pub fn phrase(self, role: &str) -> String {
        match self.0.word(role, "") {
            "" => {}
            own => return own.to_string(),
        }
        let carrier = a(self.noun("carrier"));
        match role {
            "carrier without" => format!("{carrier} without one"),
            "carriers with" => format!("{carrier} that has one"),
            _ => self.noun(role).to_string(),
        }
    }

    /// The surface marks the host writes after a `pub fn`'s line, each with whether
    /// losing it breaks a dependent ([`patina_host::surface::MarkDecl`]).
    pub fn fn_marks(self) -> impl Iterator<Item = (&'p str, bool)> {
        self.0
            .marks
            .iter()
            .filter(|(_, m)| m.on == patina_host::surface::MarkOn::Fn)
            .map(|(w, m)| (w.as_str(), m.breaking))
    }

    /// The word the host writes for its modifier of `class` (`sync` for
    /// [`ModifierClass::Replicate`] on Manifold), else `neutral`: how a message
    /// names the modifier it asks the writer to add or take away.
    pub fn modifier_word(self, class: ModifierClass, neutral: &'p str) -> &'p str {
        self.0
            .modifiers
            .iter()
            .find(|(_, m)| m.class == class)
            .map_or(neutral, |(w, _)| w.as_str())
    }

    /// The word of the side modifier that puts code on the local side (`client` of
    /// `client component` on Manifold), else `local`.
    pub fn local_side_word(self) -> &'p str {
        self.0
            .modifiers
            .iter()
            .find(|(_, m)| {
                m.class == ModifierClass::Side
                    && m.side
                        .as_deref()
                        .and_then(|s| self.0.side(s))
                        .is_some_and(|s| s.role == SideRole::Local)
            })
            .map_or("local", |(w, _)| w.as_str())
    }

    /// The host's phrases for itself (its `host` and `host's` words): how code names
    /// its own type where the mod's hides it (`engine.Aim`), and how messages say it
    /// ("the engine's `Aim`", [`crate::diag::host_named`]).
    pub fn host(self) -> crate::diag::HostWords<'p> {
        crate::diag::HostWords {
            possessive: self.noun("host's"),
            qualifier: self.noun("host"),
        }
    }
}

/// The roles a core message names a host's things by, each with the core's neutral
/// noun or phrase: what the message says when the host's profile (`words`) doesn't
/// fill the role. A plural is a role of its own, since a host's noun may not take an
/// `s`; so is a noun with its article where the article isn't `a` or `an` by the
/// noun's first letter.
///
/// | Role | Neutral noun | What it is | Manifold's |
/// |---|---|---|---|
/// | `holder` | unit | a declaration whose members code runs on a carrier | unit |
/// | `holders` | units | the plural | units |
/// | `carrier` | entity | what carries holders | entity |
/// | `host` | host | the host, as code qualifies its own types (`engine.Aim`) | engine |
/// | `host's` | host's | the host as an owner ("the engine's `Aim`") | engine's |
/// | `authority` | the authority | where the world is decided | the server |
/// | `local code` | local code | code on the local side | client code |
/// | `local machine` | the local side | where local code runs | the player's machine |
/// | `local machines` | local sides | the plural | players' machines |
/// | `authority code` | the authority's code | code that runs where the world is decided | server code |
/// | `held` | conserved or unique values | what a var may hold that can't be lost | items or coins |
///
/// Phrases, for messages whose words are the host's beyond a noun: a role says what
/// the phrase completes, and the host writes it whole, so its grammar is its own.
///
/// | Role | Completes | Manifold's |
/// |---|---|---|
/// | `rollback others` | "… run on the server; remove `predicted`" (P0830's help) | other events, `use` among them, |
/// | `local hears` | "…, not `on use`" (P0853) | client code hears `on frame` and the `sync` events of what it needs |
/// | `local hears help` | P0853's help | draw each frame in `on frame(dt: time)`; the server's code hears the rest |
/// | `local action` | "`@aim` is …: only client code hears it" (P0514) | a Local action |
/// | `local action help` | P0514's help | handle it in a `client component` (…) |
/// | `held help` | "a var that holds {held} hands them on before it goes: …" (P0975's help) | give them back, mail them, or burn them on purpose |
/// | `destroy help` | P0727's help: how a value the host counts is let go | burn its coins with a reason, or hand its stack on |
pub const NOUNS: &[(&str, &str)] = &[
    ("holder", "unit"),
    ("holders", "units"),
    ("carrier", "entity"),
    ("host", "host"),
    ("host's", "host's"),
    ("authority", "the authority"),
    ("local code", "local code"),
    ("local machine", "the local side"),
    ("local machines", "local sides"),
    ("authority code", "the authority's code"),
    ("held", "conserved or unique values"),
    ("rollback others", "other events"),
    (
        "local hears",
        "local code hears only the events its side is sent",
    ),
    ("local hears help", "handle it in the authority's code"),
    ("local action", "a local action"),
    ("local action help", "handle it in local code"),
    ("held help", "hand them on, or burn them on purpose"),
    ("destroy help", "burn what it holds, or hand it on"),
];

/// The phrases a core message completes with the host's own nouns where the host's
/// profile doesn't give them ([`Words::phrase`]): each role's neutral phrase is
/// made of the host's `carrier` noun, shown here for a host whose carrier is an
/// `entity`. A host whose things are more particular says them whole.
///
/// | Role | Completes | Neutral | Manifold's |
/// |---|---|---|---|
/// | `carrier without` | "`x` might be …, which can't take a purse" (P0212, an `if let`'s name) | an entity without one | a dropped item or an arrow |
/// | `carriers with` | "Add `with Purse` so this only runs for …" (P0212's help, a parameter) | an entity that has one | players carrying one |
pub const PHRASES: &[&str] = &["carrier without", "carriers with"];

/// `noun` with its article, as a message says it: "a unit", "an entity". A
/// noun that starts with `u` takes "a" ("a unit"): a host whose noun is said
/// otherwise gives the phrase as a role of its own.
pub fn a(noun: &str) -> String {
    let article = match noun.chars().next() {
        Some('a' | 'e' | 'i' | 'o') => "an",
        _ => "a",
    };
    format!("{article} {noun}")
}

/// Where each of the host's words stands in a file, against what its profile says:
/// a word it doesn't list, a modifier where the profile doesn't allow it, a
/// declaration written in another shape than its kind's, and a name the profile
/// reserves.
pub fn check(profile: &SurfaceProfile, tree: &SyntaxNode) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    for item in sf.kind_items() {
        kind_item(profile, item, &mut out);
    }
    for node in tree.descendants() {
        match node.kind {
            K::StructItem => {
                let s = ast::StructItem(node);
                modifiers(
                    profile,
                    s.modifiers(),
                    &ModifierTarget::Struct,
                    "a struct",
                    &mut out,
                );
            }
            K::TraitItem | K::EnumItem => {
                let what = if node.kind == K::TraitItem {
                    "a trait"
                } else {
                    "an enum"
                };
                // `value trait` is the core's own word; a trait takes no other, and
                // an enum none.
                for m in node
                    .nodes()
                    .filter_map(ast::Modifier::cast)
                    .filter(|m| node.kind != K::TraitItem || !m.is(ast::TRAIT_VALUE_WORD))
                {
                    misplaced(m, what, &mut out);
                }
            }
            K::VarMember => {
                let v = ast::VarMember(node);
                modifiers(
                    profile,
                    v.modifiers(),
                    &ModifierTarget::Var,
                    "a var",
                    &mut out,
                );
                for c in v.clauses() {
                    if let Some(w) = c
                        .word()
                        .filter(|w| !profile.var_clauses.contains_key(&w.text))
                    {
                        out.push(Diagnostic::error(
                            NOT_PATINA,
                            w.range,
                            format!("`{}` is no clause a var may have after its value", w.text),
                        ));
                    }
                }
            }
            K::EventMember => {
                let e = ast::EventMember(node);
                modifiers(
                    profile,
                    e.modifiers(),
                    &ModifierTarget::Event,
                    "an event",
                    &mut out,
                );
            }
            K::Handler => handler(profile, ast::Handler(node), &mut out),
            K::FieldMember => {
                let f = ast::FieldMember(node);
                modifiers(
                    profile,
                    f.modifiers(),
                    &ModifierTarget::Field,
                    "a field",
                    &mut out,
                );
            }
            K::Param => {
                let p = ast::Param(node);
                let what = "a value of an enum's case";
                modifiers(
                    profile,
                    p.modifiers(),
                    &ModifierTarget::CaseField,
                    what,
                    &mut out,
                );
            }
            K::ContextBlock => {
                let c = ast::ContextBlock(node);
                if let Some(w) = c
                    .keyword()
                    .filter(|w| !profile.contexts.contains_key(&w.text))
                {
                    out.push(Diagnostic::error(
                        NOT_PATINA,
                        w.range,
                        format!(
                            "`{} {{ … }}` is no block: `{}` is not a word this host knows",
                            w.text, w.text
                        ),
                    ));
                }
            }
            _ => {}
        }
        reserved_names(profile, node, &mut out);
    }
    out
}

/// A declaration's word, shape and modifiers.
fn kind_item(profile: &SurfaceProfile, item: ast::KindItem<'_>, out: &mut Vec<Diagnostic>) {
    let Some(word) = item.word() else { return };
    let Some(decl) = profile.kind(&word.text) else {
        let example = profile.word("declaration", "");
        let message = if example.is_empty() {
            format!("expected an item, found `{}`", word.text)
        } else {
            format!(
                "expected an item such as `{example}`, found `{}`",
                word.text
            )
        };
        out.push(Diagnostic::error(NOT_PATINA, word.range, message));
        return;
    };
    let written = match item.shape() {
        ItemShape::Body => KindShape::Body,
        ItemShape::For => KindShape::For,
        ItemShape::InFolder => KindShape::InFolder,
        ItemShape::Bare => KindShape::Bare,
    };
    if written != decl.shape {
        let w = &word.text;
        let form = match decl.shape {
            KindShape::Body => format!("`{w} Name {{ … }}`"),
            KindShape::For => format!("`{w} for Type {{ … }}`"),
            KindShape::InFolder => format!("`{w} Name in \"folder/\"`"),
            KindShape::Bare => format!("`{w} Name`, alone on its line"),
        };
        out.push(Diagnostic::error(
            NOT_PATINA,
            word.range,
            format!("a `{w}` is written {form}"),
        ));
    }
    let target = ModifierTarget::Kind(Some(word.text.clone()));
    let what = format!("{} `{}`", article(&word.text), word.text);
    modifiers(profile, item.modifiers(), &target, &what, out);
}

/// `a` or `an`, as the word read aloud starts: by its first letter, which serves
/// the words a profile declares.
fn article(word: &str) -> &'static str {
    match word.chars().next() {
        Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}

/// A handler's modifiers, its trigger family and its trigger options.
fn handler(profile: &SurfaceProfile, h: ast::Handler<'_>, out: &mut Vec<Diagnostic>) {
    modifiers(
        profile,
        h.modifiers(),
        &ModifierTarget::Handler,
        "a handler",
        out,
    );
    if let Some(w) = h
        .family()
        .and_then(|f| f.word())
        .filter(|w| !profile.trigger_families.contains_key(&w.text))
    {
        out.push(Diagnostic::error(
            NOT_PATINA,
            w.range,
            format!(
                "expected an event name, found `{}`: this host hears no `on {} …`",
                w.text, w.text
            ),
        ));
    }
    for o in h.options() {
        if let Some(w) = o
            .word()
            .filter(|w| !profile.trigger_options.contains_key(&w.text))
        {
            out.push(Diagnostic::error(
                NOT_PATINA,
                w.range,
                format!("`{}` is no option a timer may have", w.text),
            ));
        }
    }
}

/// Modifiers written on `what`, which is a `target`: each must be one the profile
/// lists, allowed there, with what its brackets may hold.
fn modifiers<'a>(
    profile: &SurfaceProfile,
    mods: impl Iterator<Item = ast::Modifier<'a>>,
    target: &ModifierTarget,
    what: &str,
    out: &mut Vec<Diagnostic>,
) {
    for m in mods {
        let Some(word) = m.word() else { continue };
        let Some(decl) = profile.modifier(&word.text) else {
            out.push(Diagnostic::error(
                NOT_PATINA,
                word.range,
                format!(
                    "`{}` is no word this host knows: it can't mark {what}",
                    word.text
                ),
            ));
            continue;
        };
        let allowed = decl.on.iter().any(|on| {
            on == target
                || (matches!(on, ModifierTarget::Kind(None))
                    && matches!(target, ModifierTarget::Kind(_)))
        });
        if !allowed {
            misplaced(m, what, out);
            continue;
        }
        match (&decl.arg, m.arg()) {
            (None, Some(arg)) => out.push(Diagnostic::error(
                NOT_PATINA,
                arg.range,
                format!("`{}` takes nothing in brackets", word.text),
            )),
            (Some(spec), None) if !spec.optional => out.push(Diagnostic::error(
                NOT_PATINA,
                m.range(),
                format!("`{}` needs a word in brackets", word.text),
            )),
            (Some(spec), Some(arg)) if !spec.names && !spec.words.contains_key(&arg.text) => {
                let listed: Vec<String> = spec.words.keys().map(|w| format!("`{w}`")).collect();
                out.push(Diagnostic::error(
                    NOT_PATINA,
                    arg.range,
                    format!(
                        "`{}(…)` takes {}, not `{}`",
                        word.text,
                        listed.join(" or "),
                        arg.text
                    ),
                ));
            }
            _ => {}
        }
    }
}

/// A modifier standing where its profile doesn't allow it.
fn misplaced(m: ast::Modifier<'_>, what: &str, out: &mut Vec<Diagnostic>) {
    if let Some(word) = m.word() {
        out.push(Diagnostic::error(
            NOT_PATINA,
            word.range,
            format!("`{}` can't mark {what}", word.text),
        ));
    }
}

/// A name the profile reserves, where a name is declared: the message the parser
/// gave when it knew the host's words.
fn reserved_names(profile: &SurfaceProfile, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let declares = matches!(
        node.kind,
        K::KindItem
            | K::StructItem
            | K::TraitItem
            | K::EnumItem
            | K::TypeAlias
            | K::FnMember
            | K::VarMember
            | K::SettingMember
            | K::EventMember
            | K::NeedsMember
            | K::UpgradeMember
            | K::LetStmt
            | K::ForStmt
    );
    if !declares || profile.reserved.is_empty() {
        return;
    }
    for name in node.nodes().filter(|n| n.kind == K::Name) {
        if let Some(t) = name
            .token_kind(K::Ident)
            .filter(|t| profile.is_reserved(&t.text))
        {
            out.push(Diagnostic::error(
                NOT_PATINA,
                t.range,
                format!(
                    "`{}` is a keyword, so it can't be a name: nothing could refer to it",
                    t.text
                ),
            ));
        }
    }
}

/// Whether a parameter's label is one of the host's modifiers for an enum case's
/// values (`sum amount: int` on a function's parameter): the word goes on a case
/// (A2: on a case's value it is a modifier, on a parameter a label).
pub fn case_modifier_label<'a>(
    profile: &SurfaceProfile,
    p: ast::Param<'a>,
    class: ModifierClass,
) -> Option<&'a SyntaxToken> {
    p.inner()?;
    let label = p.name()?;
    let decl = profile.modifier(&label.text)?;
    (decl.class == class && decl.on.contains(&ModifierTarget::CaseField)).then_some(label)
}

/// Whether `role` is the role of the side a context runs on.
pub fn context_role(profile: &SurfaceProfile, decl: &ContextDecl) -> Option<SideRole> {
    Some(profile.side(&decl.side)?.role)
}

#[cfg(test)]
#[path = "../tests/src/surface_test.rs"]
mod tests;
