//! What an interface another toolchain wrote may declare: a foreign surface's rules
//! [the mod-interfaces proposal, design 4; the agnostic core's stage 23].
//!
//! A mod built by another toolchain (a Rust mod's `cargo mod`) ships an interface in
//! the same format as Patina's ([`super::header`]), and Patina mods call it with full
//! checking. It says what a Patina surface says, with three differences:
//!
//! | What | Rule | Code |
//! |---|---|---|
//! | a unique struct, or a function that takes or gives one | refused: its rule (never copied, never lost) is kept by the Patina checker alone, which another language's side doesn't run | P0235 |
//! | a struct that offers a trait | refused: a trait value's functions are served by the struct's own mod through Patina's trait-value table | P0237 |
//! | a unit that offers a trait | checked as a Patina offer is (P0425 to P0428), and it declares every function the trait promises, defaults too: its own side serves each call | P0237 |
//! | code: a function's body, a handler | refused: an interface declares; the code runs on its own side | P0239 |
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
use crate::Ty;
use crate::items::UnitSig;
use crate::prelude::HostPrelude;
use crate::surface::Words;

/// What `iface`'s surface declares that its producer may not, if another toolchain
/// wrote it, and every mark neither the core nor the host declares, whoever wrote
/// it. `tree` is its text's; `units` the units its text declares as the dependent
/// reads them (their functions' types resolved), and `declared` the same units as
/// the text declares them, with what each offers; `prelude` the dependent's (the
/// surface's types declared). Each diagnostic is in the surface's file.
pub fn check(
    iface: &Interface,
    tree: &SyntaxNode,
    host: Words<'_>,
    prelude: &HostPrelude,
    units: &[&UnitSig],
    declared: &[UnitSig],
) -> Vec<Diagnostic> {
    let path = iface.path();
    let mut out = unknown_marks(iface, tree, host);
    if !iface.producer.is_patina() {
        out.extend(not_yet(iface, tree, prelude, units));
        out.extend(offers_of_units(iface, prelude, declared));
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

/// P0235, P0237 and P0239: what a foreign surface doesn't allow.
fn not_yet(
    iface: &Interface,
    tree: &SyntaxNode,
    prelude: &HostPrelude,
    units: &[&UnitSig],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let by = |what: String| by(iface, &what);
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    // A unique struct declared, and a struct that offers a trait.
    for s in sf.structs() {
        let Some(n) = s.name() else { continue };
        let held = prelude.type_of_mod(&iface.module, &n.text);
        if prelude.ty(held).is_some_and(sole) {
            out.push(unique(
                n.range,
                by(format!("declares the unique struct `{}`", n.text)),
            ));
        }
        if !s.traits().is_empty() {
            out.push(offers(
                n.range,
                &by(format!("has struct `{}` offer a trait", n.text)),
                "another toolchain's struct can't offer a Patina trait: a trait value's functions run in its struct's own mod, through the trait-value table only Patina builds; offer the trait from a unit, or declare the struct in a Patina mod",
            ));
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
    // A function that takes or gives a unique struct.
    for u in units {
        for f in &u.fns {
            let tys = f.params.iter().map(|p| p.ty).chain([f.ret]).chain(f.fails);
            if tys.into_iter().any(sole) {
                out.push(unique(
                    f.name_range,
                    by(format!(
                        "has `{}.{}` take or give a unique struct",
                        u.name, f.name
                    )),
                ));
            }
        }
    }
    out
}

/// A unit's offers of traits, checked as a Patina mod's are ([`check_traits`]:
/// each function the trait promises, with exactly its types), and P0237 for a
/// function the unit leaves to the trait's default: the default's code is Patina,
/// and the call goes to the offering mod, which serves only what it declares.
///
/// [`check_traits`]: crate::items::check_traits
fn offers_of_units(
    iface: &Interface,
    prelude: &HostPrelude,
    declared: &[UnitSig],
) -> Vec<Diagnostic> {
    let offering: Vec<UnitSig> = declared
        .iter()
        .filter(|u| u.runs() && !u.offers.is_empty())
        .cloned()
        .collect();
    let mut out: Vec<Diagnostic> = crate::items::check_traits(prelude, &offering, &[])
        .into_iter()
        .map(|(_, d)| d)
        .collect();
    for u in &offering {
        for &(t, at) in &u.offers {
            let Some(tr) = prelude.traits.get(t as usize) else {
                continue;
            };
            for tf in tr.fns.iter().filter(|tf| tf.has_default) {
                if u.func(&tf.name).is_none() {
                    out.push(offers(
                        at,
                        &by(
                            iface,
                            &format!(
                                "has `{}` offer `{}` without its `{}`",
                                u.name,
                                prelude.trait_name(t),
                                tf.name
                            ),
                        ),
                        "a unit another toolchain builds declares every function a trait promises, defaults too: the call goes to its own side, which runs no Patina default",
                    ));
                }
            }
        }
    }
    out
}

/// "`belts`'s interface (declared by cargo-mod 0.3.1) `what`".
fn by(iface: &Interface, what: &str) -> String {
    format!(
        "`{}`'s interface (declared by {}) {what}",
        iface.module, iface.producer
    )
}

/// Whether a value of `t` is or holds a unique struct: a value whose rule only the
/// Patina checker keeps. A conserved amount and a host's unique value are the
/// host's to keep, so they are not.
fn sole(t: Ty) -> bool {
    match t {
        Ty::Struct(s) => s.unique || s.fields.iter().any(|(_, t)| sole(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .any(|(_, fields)| fields.iter().any(|(_, t)| sole(*t))),
        Ty::Opt(t) | Ty::List(t) => sole(*t),
        Ty::Map(kv) => sole(kv.0) || sole(kv.1),
        _ => false,
    }
}

/// P0235 at `at`.
fn unique(at: patina_syntax::TextRange, message: String) -> Diagnostic {
    Diagnostic::error("P0235", at, message).help(
        "a unique struct keeps its rule only where the Patina checker runs: declare it in a Patina mod, or cross with a conserved amount or plain values, which the host keeps",
    )
}

/// P0237 at `at`: an offer of a trait another toolchain's mod can't make.
fn offers(at: patina_syntax::TextRange, message: &str, help: &str) -> Diagnostic {
    Diagnostic::error("P0237", at, message.to_string()).help(help.to_string())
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
