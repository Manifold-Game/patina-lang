//! Manifold's own nodes of typed code ([`HostNode`]): what its scripts write that
//! only Manifold gives meaning. Its dialect builds each as an
//! [`ExprKind::Host`](patina_sema::thir::ExprKind::Host) and its backend lowers it by
//! name.

use patina_sema::thir::HostNode;

/// `team`: in a team kind's component, the team it is on (its entity's lasting id as
/// a `Team`) [base-lib-4; the owner's Sides decision]. No values; it can't change
/// while a run lasts.
pub static TEAM: HostNode = HostNode {
    name: "team",
    shown: "team",
    steady: true,
};
