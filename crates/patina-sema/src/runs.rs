//! The host's declarations whose members run code, as the item reader takes them:
//! one [`Runs`] each, by the class its word declares ([`crate::surface`]).

use patina_syntax::ast::{self, Member};
use patina_syntax::{SyntaxToken, TextRange};

use crate::diag::Diagnostic;
use crate::items::Holder;
use crate::surface::{KindClass, SideRole, Words, holder_of};

/// A declaration whose members are read as a component's are: what one may not
/// have is said where it is written.
pub(crate) struct Runs<'t> {
    /// The word that declared it (`component`, `block`): what messages call it.
    pub word: String,
    pub name: Option<&'t SyntaxToken>,
    pub traits: Vec<&'t SyntaxToken>,
    pub members: Vec<Member<'t>>,
    /// Its side modifier for the local side (`client`), where it is written.
    pub client: Option<TextRange>,
    /// It is a per-handle declaration (`block`).
    pub block: Option<ast::KindItem<'t>>,
    /// It is a per-handle declaration with state (`item`).
    pub item: Option<ast::KindItem<'t>>,
    pub holder: Holder,
    /// A `for` declaration's type, as written, and where.
    pub gizmo_for: Option<(String, TextRange)>,
    /// Its word, where what is said of a tool or a `for` declaration points.
    pub keyword: Option<TextRange>,
    pub public: bool,
}

/// The first mark written before a declaration's word, `pub` or a modifier: what a
/// kind that takes neither is told to drop.
pub(crate) fn first_mark(k: ast::KindItem<'_>) -> Option<&SyntaxToken> {
    k.syntax()
        .token_text("pub")
        .or_else(|| k.modifiers().next().and_then(ast::Modifier::word))
}

/// The file's declarations that run code, in the order their classes are read:
/// attached (`component`), per-handle (`block`), per-handle with state (`item`),
/// tools (`brush`) and attachments for a type (`gizmo for`).
pub(crate) fn kind_runs<'t>(
    sf: ast::SourceFile<'t>,
    words: Words<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Runs<'t>> {
    let mut runs = Vec::new();
    for class in [
        KindClass::Attached,
        KindClass::PerHandle,
        KindClass::PerHandleWithState,
        KindClass::Tool,
        KindClass::AttachmentFor,
    ] {
        let Some(holder) = holder_of(class) else {
            continue;
        };
        for k in words.items(sf, class) {
            if let Some(run) = run_of(k, class, holder, words, diags) {
                runs.push(run);
            }
        }
    }
    runs
}

/// One declaration's [`Runs`]; none for a `for` declaration with no type to check.
fn run_of<'t>(
    k: ast::KindItem<'t>,
    class: KindClass,
    holder: Holder,
    words: Words<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Runs<'t>> {
    let word = k.word().map(|w| w.text.clone()).unwrap_or_default();
    let keyword = k.word().map(|w| w.range);
    let mut run = Runs {
        word,
        name: k.name(),
        traits: k.traits(),
        members: k.members().collect(),
        client: None,
        block: None,
        item: None,
        holder,
        gizmo_for: None,
        keyword: None,
        public: false,
    };
    match class {
        KindClass::Attached => {
            run.client = words.side(k.modifiers(), SideRole::Local).map(|t| t.range);
            run.public = k.is_pub();
        }
        KindClass::PerHandle => {
            run.block = Some(k);
            run.public = k.is_pub();
        }
        KindClass::PerHandleWithState => {
            run.item = Some(k);
            run.keyword = keyword;
        }
        KindClass::Tool => {
            editor_word(k, &run.word, diags);
            if let Some(t) = run.traits.first() {
                diags.push(Diagnostic::error(
                    "P0931",
                    t.range,
                    format!(
                        "a {} offers no traits: its code runs in the editor, on no entity",
                        run.word
                    ),
                ));
            }
            run.traits = Vec::new();
            run.keyword = keyword;
        }
        KindClass::AttachmentFor => {
            editor_word(k, &run.word, diags);
            // `gizmo for Hinge`: a type the parser read, else nothing to check.
            let target = k.target()?;
            if let Some(q) = target.qualifier() {
                diags.push(Diagnostic::error(
                    "P0945",
                    q.range,
                    format!(
                        "a {} for another mod's component isn't built in this compiler yet",
                        run.word
                    ),
                ));
                return None;
            }
            let t = target.name()?;
            run.name = Some(t);
            run.traits = Vec::new();
            run.gizmo_for = Some((t.text.clone(), t.range));
            run.keyword = keyword;
        }
        KindClass::Conserved | KindClass::Records => return None,
    }
    Some(run)
}

/// Editor code takes no `pub` and no modifier.
fn editor_word(k: ast::KindItem<'_>, word: &str, diags: &mut Vec<Diagnostic>) {
    if let Some(m) = first_mark(k) {
        diags.push(
            Diagnostic::error(
                "P0930",
                m.range,
                format!("a `{word}` is editor code: it takes no `{}`", m.text),
            )
            .help("editor code runs in the editor only, for players with the editor permission")
            .fix(format!("Remove {}", m.text), m.range, String::new()),
        );
    }
}

/// The members `comp`'s code was read from in its file `sf`, in order: its
/// declaration's (a `for` declaration's by the type it is for), a struct's, every
/// `extend` of its type, or the file's top-level functions. None when the file no
/// longer declares it.
pub fn members_of<'a>(
    sf: ast::SourceFile<'a>,
    words: Words<'_>,
    comp: &crate::items::ComponentSig,
) -> Option<Vec<Member<'a>>> {
    let named = |n: Option<&SyntaxToken>| n.is_some_and(|n| n.text == comp.name);
    if let Some(class) = crate::surface::class_of_holder(&comp.holder) {
        let mut items = words.items(sf, class);
        let found = if class == KindClass::AttachmentFor {
            items.find(|g| {
                g.target()
                    .and_then(|t| t.name())
                    .is_some_and(|n| comp.gizmo_for.as_ref().is_some_and(|(c, _)| *c == n.text))
            })
        } else {
            items.find(|k| named(k.name()))
        };
        return found.map(|k| k.members().collect());
    }
    Some(match comp.holder {
        Holder::Struct(_) => sf.structs().find(|s| named(s.name()))?.members().collect(),
        // Every `extend` block of the type in the file, in order: the checker holds
        // them as one.
        Holder::Extend(_) => sf
            .extends()
            .filter(|e| named(e.path().last().copied()))
            .flat_map(|e| e.members())
            .collect(),
        // The functions at the top of the file [D4].
        _ => sf.top_fns().map(Member::Fn).collect(),
    })
}
