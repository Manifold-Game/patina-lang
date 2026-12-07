//! The host's declarations whose members run code, as the item reader takes them:
//! one [`Runs`] each, by the class its word declares ([`crate::surface`]).

use patina_syntax::ast::{self, Member};
use patina_syntax::{SyntaxToken, TextRange};

use crate::kinds::KindId;
use crate::surface::{KindClass, KindShape, SideRole, Words};

/// A declaration of a host kind whose members are read as a unit's: the core's
/// reading of its head, before the host's dialect sees it
/// ([`crate::dialect::ItemStep::Head`]).
pub(crate) struct Runs<'t> {
    /// The declaration.
    pub item: ast::KindItem<'t>,
    /// Its kind.
    pub kind: KindId,
    /// The word that declared it (`component`, `block`): what messages call it.
    pub word: String,
    pub name: Option<&'t SyntaxToken>,
    pub traits: Vec<&'t SyntaxToken>,
    pub members: Vec<Member<'t>>,
    /// Its side modifier for the local side (`client`), where it is written.
    pub local_side: Option<TextRange>,
    /// A `for` declaration's type, as written, and where.
    pub for_type: Option<(String, TextRange)>,
    pub public: bool,
}

/// The first mark written before a declaration's word, `pub` or a modifier: what a
/// kind that takes neither is told to drop.
pub fn first_mark(k: ast::KindItem<'_>) -> Option<&SyntaxToken> {
    k.syntax()
        .token_text("pub")
        .or_else(|| k.modifiers().next().and_then(ast::Modifier::word))
}

/// The file's declarations that run code, in the order their classes are read:
/// attached (`component`), per-handle (`block`), per-handle with state (`item`),
/// tools (`brush`) and attachments for a type (`gizmo for`); within a class, in the
/// file's order.
pub(crate) fn kind_runs<'t>(sf: ast::SourceFile<'t>, words: Words<'_>) -> Vec<Runs<'t>> {
    let mut runs = Vec::new();
    for class in [
        KindClass::Attached,
        KindClass::PerHandle,
        KindClass::PerHandleWithState,
        KindClass::Tool,
        KindClass::AttachmentFor,
    ] {
        for k in words.items(sf, class) {
            if let Some(run) = run_of(k, words) {
                runs.push(run);
            }
        }
    }
    runs
}

/// One declaration's [`Runs`]; none for a `for` declaration with no type to check.
fn run_of<'t>(k: ast::KindItem<'t>, words: Words<'_>) -> Option<Runs<'t>> {
    let kind = words.kind_of(k)?;
    let decl = words.kind_decl(kind)?;
    let mut run = Runs {
        item: k,
        kind,
        word: k.word().map(|w| w.text.clone()).unwrap_or_default(),
        name: k.name(),
        traits: k.traits(),
        members: k.members().collect(),
        local_side: None,
        for_type: None,
        public: false,
    };
    match kind.class() {
        KindClass::Attached => {
            run.local_side = words.side(k.modifiers(), SideRole::Local).map(|t| t.range);
            run.public = k.is_pub();
        }
        KindClass::PerHandle => run.public = k.is_pub(),
        _ => {}
    }
    if decl.shape == KindShape::For {
        // `gizmo for Hinge`: a type the parser read, else nothing to check. It is
        // named for its type, and offers nothing of its own.
        let t = k.target()?.name()?;
        run.name = Some(t);
        run.traits = Vec::new();
        run.for_type = Some((t.text.clone(), t.range));
    }
    Some(run)
}

/// The members `comp`'s code was read from in its file `sf`, in order: its
/// declaration's (a `for` declaration's by the type it is for), a struct's, every
/// `extend` of its type, or the file's top-level functions. None when the file no
/// longer declares it.
pub fn members_of<'a>(
    sf: ast::SourceFile<'a>,
    words: Words<'_>,
    comp: &crate::items::UnitSig,
) -> Option<Vec<Member<'a>>> {
    let named = |n: Option<&SyntaxToken>| n.is_some_and(|n| n.text == comp.name);
    if let Some(kind) = comp.kind() {
        let mut items = words.items_of(sf, kind);
        let found = match &comp.for_type {
            Some((target, _)) => items.find(|g| {
                g.target()
                    .and_then(|t| t.name())
                    .is_some_and(|n| *target == n.text)
            }),
            None => items.find(|k| named(k.name())),
        };
        return found.map(|k| k.members().collect());
    }
    Some(match comp.holder {
        crate::items::Holder::Struct(_) => {
            sf.structs().find(|s| named(s.name()))?.members().collect()
        }
        // Every `extend` block of the type in the file, in order: the checker holds
        // them as one.
        crate::items::Holder::Extend(_) => sf
            .extends()
            .filter(|e| named(e.path().last().copied()))
            .flat_map(|e| e.members())
            .collect(),
        // The functions at the top of the file [D4].
        _ => sf.top_fns().map(Member::Fn).collect(),
    })
}
