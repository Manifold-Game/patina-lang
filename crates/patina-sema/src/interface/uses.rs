//! What a mod's own code does with its dependencies' surfaces: a contract mod's
//! limits, uses of what a dependency deprecates or makes optional, and the functions
//! a surface lists [X2, X5, X6].

use std::collections::BTreeSet;

use patina_syntax::{SyntaxNode, SyntaxToken, ast};

use super::marks;
use crate::prelude::HostPrelude;
use crate::surface::{KindClass, Words};
use crate::ty::Ty;

/// What a contract mod (`kind = "contract"` in `mod.toml`) may hold: traits, enums and
/// structs, the vocabulary two mods agree on, and no code. A unit of any kind,
/// an `extend`, an amount, a data kind, a host item or a struct's function is an error
/// (P0448) [X2; crossmod-1]. A trait's default stays: it is compiled into each
/// offerer.
pub fn contract_check(tree: &SyntaxNode, host: Words<'_>) -> Vec<crate::Diagnostic> {
    use patina_syntax::SyntaxKind as K;
    let mut out = Vec::new();
    let refuse = |at: patina_syntax::TextRange, what: &str| {
        crate::Diagnostic::error(
            "P0448",
            at,
            format!("a contract mod holds only traits, enums and structs, not {what}"),
        )
        .help("a contract is what mods agree on; the code that offers or uses it goes in a mod of its own")
    };
    for item in tree.nodes() {
        // A declaration of the host's, by its word: `a component`, `a data kind`.
        let declared = ast::KindItem::cast(item).map(|k| {
            let word = k.word().map_or("", |w| w.text.as_str());
            let article = if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            match host.class_of(k) {
                Some(KindClass::Records) => format!("{article} {word} kind"),
                _ => format!("{article} {word}"),
            }
        });
        let what = match item.kind {
            K::TraitItem | K::EnumItem | K::Error => continue,
            K::StructItem => {
                if let Some(f) = item.nodes().find(|n| n.kind == K::FnMember) {
                    let at = f
                        .nodes()
                        .find(|n| n.kind == K::Name)
                        .map_or(f.range, |n| n.range);
                    out.push(refuse(at, "a struct's function, which is code"));
                }
                continue;
            }
            K::KindItem => declared.as_deref().unwrap_or("a declaration"),
            K::ExtendItem => "an `extend`",
            K::HostItem => "a host item",
            _ => continue,
        };
        let at = item
            .nodes()
            .find(|n| n.kind == K::Name)
            .map_or(item.range, |n| n.range);
        out.push(refuse(at, what));
    }
    out
}

/// P0449 where a mod's own files name a type or unit its dependency marks
/// `deprecated("…")` [X6; crossmod-1 I]. A name the mod declares itself is its own.
/// (A deprecated function or event is warned where it is called or heard.)
pub fn deprecated_uses(
    prelude: &crate::prelude::HostPrelude,
    units: &[crate::items::UnitSig],
    files: &[(&str, &SyntaxNode)],
) -> Vec<(String, crate::Diagnostic)> {
    let mut out = Vec::new();
    if prelude.deprecated.keys().all(|k| k.contains('.')) {
        return out;
    }
    fn names<'a>(node: &'a SyntaxNode, inside: bool, f: &mut dyn FnMut(&'a SyntaxToken, bool)) {
        let inside = inside || node.kind == patina_syntax::SyntaxKind::Name;
        for child in &node.children {
            match child {
                patina_syntax::SyntaxElement::Node(n) => names(n, inside, f),
                patina_syntax::SyntaxElement::Token(t)
                    if t.kind == patina_syntax::SyntaxKind::Ident =>
                {
                    f(t, inside)
                }
                patina_syntax::SyntaxElement::Token(_) => {}
            }
        }
    }
    let mut own = BTreeSet::new();
    for (_, tree) in files {
        names(tree, false, &mut |t, declared| {
            if declared {
                own.insert(t.text.clone());
            }
        });
    }
    let module_of = |name: &str| -> Option<String> {
        prelude.origins.get(name).cloned().or_else(|| {
            units
                .iter()
                .find(|c| c.is_attached() && c.name == name)
                .and_then(|c| c.foreign.clone())
        })
    };
    for (file, tree) in files {
        names(tree, false, &mut |t, declared| {
            if declared || own.contains(&t.text) {
                return;
            }
            if let Some(why) = prelude.deprecated.get(&t.text)
                && let Some(module) = module_of(&t.text)
            {
                out.push((
                    file.to_string(),
                    crate::check::deprecated_use(t.range, &t.text, &module, why),
                ));
            }
        });
    }
    out
}

/// P0621 where a mod's own files name a type or unit of an optional dependency
/// outside an `if mod` block for it [X5; crossmod-1 O]: when the mod isn't loaded the
/// name is nothing. A unit's `needs` of one is outside every block. A name the
/// mod declares itself is its own.
pub fn optional_uses(
    prelude: &crate::prelude::HostPrelude,
    units: &[crate::items::UnitSig],
    files: &[(&str, &SyntaxNode)],
) -> Vec<(String, crate::Diagnostic)> {
    let mut out = Vec::new();
    if prelude.optional.is_empty() {
        return out;
    }
    let same = |a: &str, b: &str| a == b || a.replace('-', "_") == b.replace('-', "_");
    // Whose optional dependency's a name is.
    let module_of = |name: &str| -> Option<String> {
        prelude
            .origins
            .get(name)
            .cloned()
            .or_else(|| {
                units
                    .iter()
                    .find(|c| (c.is_attached() || c.is(KindClass::PerHandle)) && c.name == name)
                    .and_then(|c| c.foreign.clone())
            })
            .filter(|m| prelude.optional.contains(m))
    };
    fn walk<'a>(
        node: &'a SyntaxNode,
        inside: bool,
        scope: &mut Vec<String>,
        f: &mut dyn FnMut(&'a SyntaxToken, bool, &[String]),
    ) {
        use patina_syntax::{SyntaxElement as E, SyntaxKind as K};
        // A name declares, except one a `with` lists: that names a unit
        // (`Player with Purse`). An `import` names what the file uses inside `if mod`,
        // and what an `extend` adds to is declared elsewhere.
        if node.kind == K::ImportItem {
            return;
        }
        if node.kind == K::ExtendItem {
            for child in &node.children {
                if let E::Node(n) = child {
                    if n.kind == K::Name {
                        for t in n.children.iter().filter_map(|c| match c {
                            E::Token(t) if t.kind == K::Ident => Some(t),
                            _ => None,
                        }) {
                            f(t, inside, scope);
                        }
                    } else {
                        walk(n, inside, scope, f);
                    }
                }
            }
            return;
        }
        let inside = inside || node.kind == K::Name;
        // `if mod x { … }`: its block, and nothing after it, is x's.
        let opened = (node.kind == K::IfStmt)
            .then(|| ast::IfStmt::cast(node).and_then(|i| i.if_mod()))
            .flatten()
            .map(|t| t.text.clone());
        let mut body_seen = false;
        for child in &node.children {
            match child {
                E::Node(n) => {
                    let opens = opened.is_some() && n.kind == K::Block && !body_seen;
                    if n.kind == K::Block {
                        body_seen = true;
                    }
                    if opens {
                        scope.push(opened.clone().unwrap_or_default());
                    }
                    if node.kind == K::WithClause && n.kind == K::Name {
                        for c in &n.children {
                            match c {
                                E::Token(t) if t.kind == K::Ident => f(t, inside, scope),
                                E::Node(m) => walk(m, inside, scope, f),
                                E::Token(_) => {}
                            }
                        }
                        continue;
                    }
                    walk(n, inside, scope, f);
                    if opens {
                        scope.pop();
                    }
                }
                E::Token(t) if t.kind == K::Ident && node.kind != K::IfMod => f(t, inside, scope),
                E::Token(_) => {}
            }
        }
    }
    let mut own = BTreeSet::new();
    for (_, tree) in files {
        walk(tree, false, &mut Vec::new(), &mut |t, declared, _| {
            if declared {
                own.insert(t.text.clone());
            }
        });
    }
    for (file, tree) in files {
        walk(tree, false, &mut Vec::new(), &mut |t, declared, scope| {
            if declared || own.contains(&t.text) {
                return;
            }
            // What the file imports is whose it imports it from.
            let imported = prelude
                .imports
                .iter()
                .find(|i| i.file == *file && i.called == t.text)
                .map(|i| i.module.clone())
                .filter(|m| prelude.optional.contains(m));
            let Some(module) = imported.or_else(|| module_of(&t.text)) else {
                return;
            };
            if scope.iter().any(|s| same(s, &module)) {
                return;
            }
            out.push((
                file.to_string(),
                crate::Diagnostic::error(
                    "P0621",
                    t.range,
                    format!(
                        "`{}` is `{module}`'s, an optional dependency: it exists only inside `if mod {}`",
                        t.text,
                        module.replace('-', "_")
                    ),
                )
                .help(format!(
                    "use it inside `if mod {} {{ … }}`, which runs when `{module}` is loaded",
                    module.replace('-', "_")
                )),
            ));
        });
    }
    out
}

/// A function a dependency's surface lists: a `pub fn` of one of its `pub`
/// units, its signature as the mod being built names its types, and whether
/// it computes only [H3, X4]: what a call of it from this mod does, and what the
/// host's rules may name of it. Its body stays with its mod.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DepFn {
    /// The dependency, by its id (`base-logic`).
    pub module: String,
    pub unit: String,
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub computes_only: bool,
}

/// The functions dependency `module`'s surface lists ([`crate::Interface`]): its
/// text's tree. A function whose types the mod being built can't
/// name is left out: no place a brain file has could take it.
pub fn surface_fns(
    prelude: &HostPrelude,
    module: &str,
    tree: &patina_syntax::SyntaxNode,
) -> Vec<DepFn> {
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return Vec::new();
    };
    // Its types as its own file names them [X1].
    let file = (prelude.type_files.iter())
        .find(|(_, of)| *of == module)
        .map_or("", |(file, _)| file.as_str());
    let mut out = Vec::new();
    let words = prelude.words();
    for c in words.items(sf, KindClass::Attached) {
        let Some(unit) = c.name() else { continue };
        for m in c.members() {
            let ast::Member::Fn(f) = m else { continue };
            let Some(name) = f.name() else { continue };
            let mut diags = Vec::new();
            let mut ty = |t: Option<ast::TypeRef<'_>>| {
                t.and_then(|t| crate::items::written_type_in(prelude, file, &[], t, &mut diags))
                    .filter(|t| !t.is_error())
            };
            let params: Option<Vec<Ty>> = f.params().map(|p| ty(p.ty())).collect();
            let ret = match f.ret() {
                Some(r) => ty(Some(r)),
                None => Some(Ty::Unit),
            };
            let (Some(params), Some(ret)) = (params, ret) else {
                continue;
            };
            // The surface marks one that computes only (`@computes_only`).
            let computes_only = ast::marks(f.syntax()).any(|m| m.word() == marks::COMPUTES_ONLY);
            out.push(DepFn {
                module: module.to_string(),
                unit: unit.text.clone(),
                name: name.text.clone(),
                params,
                ret,
                computes_only,
            });
        }
    }
    out
}
