//! What an interface another toolchain wrote may declare: a foreign surface's version
//! 1 [the mod-interfaces proposal, design 4].
//!
//! A mod built by another toolchain (a Rust mod's `cargo mod`) ships an interface in
//! the same format as Patina's ([`super::header`]), and Patina mods call it with full
//! checking. Some of what a Patina surface says can only be kept by a Patina run, so
//! such a surface may not say it yet:
//!
//! | Not yet | Why | Code |
//! |---|---|---|
//! | a conserved kind, a unique struct, a function that takes or gives a conserved or unique value | their guarantees need the Patina run's ledger | P0235 |
//! | a function that waits (`@waits`) | another language's side can't pause a call yet | P0236 |
//! | a unit or a struct that offers a trait | a trait's shape has no published hash yet | P0237 |
//! | code: a function's body, a handler | an interface declares; the code runs on its own side | P0239 |
//!
//! Every producer, Patina included, is held to the marks the core and the host
//! declare (P0238). Each refusal is at the declaration, in the dependency's surface
//! file, and names the producer; a dependent's own uses of what is refused fail as
//! uses of what isn't there.

use patina_syntax::{SyntaxNode, SyntaxToken, ast};

use super::{Interface, marks};
use crate::Diagnostic;
use crate::items::UnitSig;
use crate::prelude::HostPrelude;
use crate::surface::{KindClass, Words};

/// What `iface`'s surface declares that its producer may not, if another toolchain
/// wrote it, and every mark neither the core nor the host declares, whoever wrote
/// it. `tree` is its text's, `units` the units its text declares as the dependent
/// reads them (their functions' types resolved), `prelude` the dependent's (the
/// surface's types declared). Each diagnostic is in the surface's file.
pub fn check(
    iface: &Interface,
    tree: &SyntaxNode,
    host: Words<'_>,
    prelude: &HostPrelude,
    units: &[&UnitSig],
) -> Vec<Diagnostic> {
    let path = iface.path();
    let mut out = unknown_marks(iface, tree, host);
    if !iface.producer.is_patina() {
        out.extend(not_yet(iface, tree, host, prelude, units));
    }
    out.into_iter().map(|d| d.in_file(&path)).collect()
}

/// P0238 for each mark that is neither the core's ([`marks::CORE`]) nor one the host's
/// profile declares.
fn unknown_marks(iface: &Interface, tree: &SyntaxNode, host: Words<'_>) -> Vec<Diagnostic> {
    let known: Vec<&str> = marks::CORE
        .iter()
        .copied()
        .chain(host.fn_marks().map(|m| m.0))
        .collect();
    tree.descendants()
        .into_iter()
        .filter_map(ast::Mark::cast)
        .filter(|m| !known.contains(&m.word()))
        .map(|m| {
            Diagnostic::error(
                "P0238",
                m.range(),
                format!(
                    "`@{}` is no mark the core or the host declares, in `{}`'s interface (declared by {})",
                    m.word(),
                    iface.module,
                    iface.producer
                ),
            )
            .help(format!("the marks are {}", list(&known)))
        })
        .collect()
}

/// P0235–P0237 and P0239: what version 1 of a foreign surface doesn't allow.
fn not_yet(
    iface: &Interface,
    tree: &SyntaxNode,
    host: Words<'_>,
    prelude: &HostPrelude,
    units: &[&UnitSig],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let by = |what: String| {
        format!(
            "`{}`'s interface (declared by {}) {what}",
            iface.module, iface.producer
        )
    };
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    // A conserved kind, and a unique struct, declared.
    for a in host.items(sf, KindClass::Conserved) {
        let at = a.name().map_or(a.range(), |n| n.range);
        out.push(unique(
            at,
            by(format!("declares the conserved kind `{}`", name(a.name()))),
        ));
    }
    for s in sf.structs() {
        let Some(n) = s.name() else { continue };
        let held = prelude.type_of_mod(&iface.module, &n.text);
        if prelude.ty(held).is_some_and(|t| t.is_unique()) {
            out.push(unique(
                n.range,
                by(format!("declares the unique struct `{}`", n.text)),
            ));
        }
        if !s.traits().is_empty() {
            out.push(offers(
                n,
                &by(format!("has struct `{}` offer a trait", n.text)),
            ));
        }
    }
    // A unit that offers a trait.
    for k in sf.kind_items() {
        if let Some(n) = k.name()
            && !k.traits().is_empty()
        {
            out.push(offers(n, &by(format!("has `{}` offer a trait", n.text))));
        }
    }
    // Code: a function's body, a handler. An interface another toolchain writes
    // declares; its code runs on its own side.
    for n in tree.descendants() {
        let code = match n.kind {
            patina_syntax::SyntaxKind::Handler => Some(n.range),
            patina_syntax::SyntaxKind::FnMember => ast::FnMember::cast(n)
                .filter(|f| f.body().is_some() || f.arrow_value().is_some())
                .map(|f| f.name().map_or(n.range, |t| t.range)),
            _ => None,
        };
        if let Some(at) = code {
            out.push(
                Diagnostic::error("P0239", at, by("holds code, which an interface doesn't".into()))
                    .help("an interface declares: write the function's signature alone, and its code in the mod"),
            );
        }
    }
    // A function that waits, or takes or gives what is unique.
    for u in units {
        for f in &u.fns {
            let tys = f.params.iter().map(|p| p.ty).chain([f.ret]).chain(f.fails);
            if tys.into_iter().any(|t| t.is_unique()) {
                out.push(unique(
                    f.name_range,
                    by(format!(
                        "has `{}.{}` take or give a conserved or unique value",
                        u.name, f.name
                    )),
                ));
            }
            if f.waits_itself {
                out.push(
                    Diagnostic::error(
                        "P0236",
                        f.name_range,
                        by(format!("marks `{}.{}` `@waits`", u.name, f.name)),
                    )
                    .help("a function another toolchain builds can't wait yet: give its result back at once, and let the caller wait on an event it raises"),
                );
            }
        }
    }
    out
}

fn name(t: Option<&SyntaxToken>) -> &str {
    t.map_or("", |t| t.text.as_str())
}

/// P0235 at `at`.
fn unique(at: patina_syntax::TextRange, message: String) -> Diagnostic {
    Diagnostic::error("P0235", at, message).help(
        "conserved and unique values keep their guarantees only inside a Patina run; declare them in a Patina mod, and pass plain values across",
    )
}

/// P0237 at the name of what offers a trait.
fn offers(n: &SyntaxToken, message: &str) -> Diagnostic {
    Diagnostic::error("P0237", n.range, message.to_string()).help(
        "another toolchain's mod can't offer a Patina trait yet: declare the functions on the unit itself, or offer the trait from a Patina mod",
    )
}

/// `@a`, `@b` and `@c`.
fn list(words: &[&str]) -> String {
    let marks: Vec<String> = words.iter().map(|w| format!("`@{w}`")).collect();
    match marks.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => "none".into(),
    }
}
