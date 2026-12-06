//! Minting a dependency's amount [E7; rung 13]: it takes its owner's grant, which the
//! mod asks for in its `uses` (`item.mint-granted`). The grant itself is the owner's
//! data, which the engine checks at load and at the mint.

use patina_sema::diag::Diagnostic;
use patina_sema::dialect::ModBodies;
use patina_sema::thir::{ExprKind, Node, walk};

/// The platform node a mod asks for to mint a dependency's amount.
pub const MINT_GRANTED: &str = "item.mint-granted";

/// P0472 at each mint of a dependency's amount, when the mod's `uses` doesn't ask for
/// [`MINT_GRANTED`].
pub fn check(m: &ModBodies<'_>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if m.uses.iter().any(|u| u == MINT_GRANTED) {
        return out;
    }
    for b in m.bodies() {
        walk(&b.body.stmts, &mut |node| {
            if let Node::Expr(e) = node
                && let ExprKind::Mint { amount, .. } = &e.kind
                && let Some((_, owner)) = m
                    .amount_owners
                    .iter()
                    .find(|(i, _)| *i == usize::from(*amount))
            {
                let name = &m.amounts[usize::from(*amount)];
                out.push(
                    Diagnostic::error(
                        "P0472",
                        e.range,
                        format!(
                            "`{name}` is `{owner}`'s: minting it takes `item.mint-granted` under `[permissions] uses` in mod.toml"
                        ),
                    )
                    .help(format!(
                        "and `{owner}` names this mod in its `data/declarations/mint_grants.ron`"
                    ))
                    .in_file(b.file),
                );
            }
            true
        });
    }
    out
}
