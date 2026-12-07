//! Manifold's names code reads without declaring them, beyond what its kinds'
//! receivers say in the profile (`surface.json`'s `receivers`): a team kind's
//! component names its team, and an item, a block and a component a block keeps on
//! its cell are no entity [O6, B1, B3; base-lib-4].

use patina_sema::Diagnostic;
use patina_sema::dialect::BodyApi;
use patina_sema::kinds::KindClass;
use patina_sema::thir::{Expr, ExprKind, HostExpr};
use patina_syntax::{SyntaxToken, TextRange};

/// What name `t` is in the body `api` checks, when it is one of Manifold's: `None`
/// for the core's to find.
pub fn name(api: &mut BodyApi<'_>, t: &SyntaxToken, range: TextRange) -> Option<Expr> {
    let unit = api.unit();
    match t.text.as_str() {
        // A team kind's component names the team it is on: `team` (its entity's
        // lasting id) [base-lib-4; the owner's Sides decision: a team's members have
        // one owner, its kind's component].
        "team" if unit.is_attached() && own_team_kind(api) => {
            let ty = api.prelude().host_ty("Team")?;
            Some(Expr {
                kind: ExprKind::Host(Box::new(HostExpr {
                    node: &super::nodes::TEAM,
                    args: Vec::new(),
                })),
                ty,
                range,
            })
        }
        // An item's code runs for a stack its holder holds: `holder` is the holder,
        // `item` the stack; the stack is no entity [items-1].
        "entity" if unit.is(KindClass::PerHandleWithState) => {
            api.report(
                Diagnostic::error(
                    "P0465",
                    t.range,
                    "an item is not an entity: `holder` is who holds it, and `item` the stack",
                )
                .fix("change it to `holder`", t.range, "holder"),
            );
            Some(Expr::error(range))
        }
        "entity" | "holder" if unit.is(KindClass::PerHandle) => {
            let name = unit.name.clone();
            api.report(Diagnostic::error(
                "P0465",
                t.range,
                format!("a block is not an entity: `block` is the {name} this code runs for"),
            ));
            Some(Expr::error(range))
        }
        // A component a block needs is kept on the block's cell, and runs there:
        // it has no entity [B3; blocks-1b].
        "entity" | "holder" if unit.is_attached() => {
            let b = api.units().iter().find(|c| {
                c.is(KindClass::PerHandle) && c.needs.iter().any(|n| n.component == unit.name)
            })?;
            let (held, block) = (unit.name.clone(), b.name.clone());
            api.report(Diagnostic::error(
                "P0465",
                t.range,
                format!(
                    "`{held}` is kept on `{block}`'s cell, and a block is not an entity: its code has no `{}`",
                    t.text
                ),
            ));
            Some(Expr::error(range))
        }
        _ => None,
    }
}

/// Whether the body's component is a team kind's: its key is a `team_kind` the data
/// declares (`Party` of `base:party`).
fn own_team_kind(api: &BodyApi<'_>) -> bool {
    api.prelude()
        .component_keys
        .get(&api.unit().name)
        .is_some_and(|key| api.assets().has(key, "team_kind"))
}
