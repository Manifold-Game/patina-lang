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
    prelude: &crate::prelude::HostPrelude,
    comp: &crate::items::UnitSig,
) -> Option<Vec<Member<'a>>> {
    let words = prelude.words();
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
        // A glue mod's, for the unit of the mod its blocks name: its holder has the
        // name the mod holds that unit under, which may not be the one written [X1].
        crate::items::Holder::Extend(_) if comp.glue_for.is_some() => {
            let glue = comp.glue_for.as_ref()?;
            sf.extends()
                .filter(|e| {
                    let path = e.path();
                    let module = (path.len() > 1).then(|| path[0].text.as_str());
                    path.last().is_some_and(|n| n.text == glue.name)
                        && module == glue.module.as_deref()
                })
                .flat_map(|e| e.members())
                .collect()
        }
        // Every `extend` block of the type in the file, in order, whichever of its
        // names each writes: the checker holds them as one.
        crate::items::Holder::Extend(ty) => sf
            .extends()
            .filter(|e| {
                prelude
                    .extended_type(&comp.file, &e.path())
                    .is_some_and(|(_, t)| t == ty)
            })
            .flat_map(|e| e.members())
            .collect(),
        // The functions at the top of the file [D4].
        _ => sf.top_fns().map(Member::Fn).collect(),
    })
}

/// The code function `fi` of `comp` was read from, to check it alone: its own
/// member, the handler whose code it became (a handler or a timer whose code may
/// wait, [`crate::check::BodySyntax::HandlerFn`]), or a trait's default, in the file
/// that declares the trait. `file` gives a file's tree by its path. None for a
/// function made from no code of its own (a getter, a held call, a task's wrapper)
/// or whose file no longer declares it.
pub fn fn_syntax<'a>(
    comp: &crate::items::UnitSig,
    fi: usize,
    prelude: &crate::prelude::HostPrelude,
    file: impl Fn(&str) -> Option<ast::SourceFile<'a>>,
) -> Option<crate::check::BodySyntax<'a>> {
    use crate::check::BodySyntax;
    let f = comp.fns.get(fi)?;
    if f.held.is_some() || f.getter.is_some() {
        return None;
    }
    if let Some(d) = &f.default_of {
        let fs = file(&d.file)?
            .traits()
            .find(|t| t.name().is_some_and(|n| n.text == d.trait_name))?
            .fns()
            .find(|x| x.name().is_some_and(|n| n.text == d.function))?;
        return Some(BodySyntax::Fn(fi, fs));
    }
    let members = members_of(file(&comp.file)?, prelude, comp)?;
    match (f.of_handler, members.get(f.member_index).copied()?) {
        (Some(hi), _) => match members.get(comp.handlers.get(hi)?.member_index).copied()? {
            Member::Handler(hs) => Some(BodySyntax::HandlerFn(fi, hs)),
            _ => None,
        },
        (None, Member::Fn(fs)) => Some(BodySyntax::Fn(fi, fs)),
        _ => None,
    }
}
