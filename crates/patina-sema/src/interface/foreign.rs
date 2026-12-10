//! What an interface another toolchain wrote may declare: a foreign surface's rules
//! [the mod-interfaces proposal, design 4; the agnostic core's stage 23].
//!
//! A mod built by another toolchain (a Rust mod's `cargo mod`) ships an interface in
//! the same format as Patina's ([`super::header`]), and Patina mods call it with full
//! checking. It says what a Patina surface says, and one thing more is refused:
//!
//! | What | Rule | Code |
//! |---|---|---|
//! | code: a function's body, a handler | refused: an interface declares; the code runs on its own side | P0239 |
//!
//! Everything else crosses as it does from a Patina mod [stage 39]:
//!
//! - a unique struct, and a function that takes or gives one: the value is handed
//!   over, never copied, and the producer's side keeps that rule as Patina's checker
//!   does (a Rust mod's generated type is neither `Clone` nor droppable outside a
//!   call that hands it on);
//! - a struct that offers a trait: a trait value of it is called through the host,
//!   which routes the call to the struct's own mod;
//! - a unit that offers a trait, checked as a Patina offer is (P0425 to P0428), and
//!   which may leave a function to the trait's default: the default runs in the
//!   trait's own mod ([`crate::defaults`]).
//!
//! What the host keeps is open to every producer: a conserved amount and a host's
//! unique value (Manifold's item stack) cross as the handle the run holds them by,
//! and the host's ledger, not the producer, keeps their count. A function marked
//! `@waits` waits whoever built it; a host whose calls between mods can't pause yet
//! refuses the call where a dependent makes it (P0980), as it does a Patina mod's.
//!
//! Every producer, Patina included, is held to the marks the core and the host
//! declare (P0238). Each refusal is at the declaration, in the dependency's surface
//! file, and names the producer; a dependent's own uses of what is refused fail as
//! uses of what isn't there.

use patina_syntax::{SyntaxNode, ast};

use super::{Interface, marks};
use crate::Diagnostic;
use crate::items::UnitSig;
use crate::prelude::HostPrelude;
use crate::surface::Words;

/// What `iface`'s surface declares that its producer may not, if another toolchain
/// wrote it, and every mark neither the core nor the host declares, whoever wrote
/// it. `tree` is its text's; `declared` the units the text declares, with what each
/// offers; `prelude` the dependent's (the surface's types declared). Each diagnostic
/// is in the surface's file.
pub fn check(
    iface: &Interface,
    tree: &SyntaxNode,
    host: Words<'_>,
    prelude: &HostPrelude,
    declared: &[UnitSig],
) -> Vec<Diagnostic> {
    let path = iface.path();
    let mut out = unknown_marks(iface, tree, host);
    if !iface.producer.is_patina() {
        out.extend(code(iface, tree));
        out.extend(offers_of_units(prelude, declared));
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

/// P0239: code, which a foreign surface doesn't hold.
fn code(iface: &Interface, tree: &SyntaxNode) -> Vec<Diagnostic> {
    let mut out = Vec::new();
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
                Diagnostic::error(
                    "P0239",
                    at,
                    by(iface, "holds code, which an interface doesn't"),
                )
                .help("an interface declares: write the function's signature alone, and its code in the mod"),
            );
        }
    }
    out
}

/// A unit's offers of traits, checked as a Patina mod's are ([`check_traits`]:
/// each function the trait promises, with exactly its types). A function it leaves
/// to the trait's default is the trait's mod's to run ([`crate::defaults`]).
///
/// [`check_traits`]: crate::items::check_traits
fn offers_of_units(prelude: &HostPrelude, declared: &[UnitSig]) -> Vec<Diagnostic> {
    let offering: Vec<UnitSig> = declared
        .iter()
        .filter(|u| u.runs() && !u.offers.is_empty())
        .cloned()
        .collect();
    crate::items::check_unit_offers(prelude, &offering)
        .into_iter()
        .map(|(_, d)| d)
        .collect()
}

/// "`belts`'s interface (declared by cargo-mod 0.3.1) `what`".
fn by(iface: &Interface, what: &str) -> String {
    format!(
        "`{}`'s interface (declared by {}) {what}",
        iface.module, iface.producer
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
