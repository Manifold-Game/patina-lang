//! Manifold's host forms: host calls whose arguments its rules read themselves, which
//! the profile lists (`surface.json`'s `host_forms`) and the core hands to
//! [`patina_sema::dialect::Dialect::resolve`].
//!
//! | Form | Target | What it checks |
//! |---|---|---|
//! | `requests.send(Component.request, …)` | [`REQUEST_SEND`] | the request named, and its values [A7, P6] |
//! | `Loot.roll(table)` | [`LOOT_ROLL`] | the call's place goes with it [B7] |
//! | `analytics.emit("name", key: value, …)` | [`ANALYTICS_EMIT`] | the event's name and fields [TIER-2 A4] |
//! | `world.spawn(kind, at:, with:)` | [`SPAWN`] | `with:`'s components and vars [TIER-2 D6] |
//! | `player.open_screen(@screen, on:)` | [`SCREEN_OPEN`]`…` | what the screen is about [C5] |

pub mod analytics;
pub mod requests;
pub mod screens;
pub mod spawn;

use patina_sema::Diagnostic;
use patina_sema::dialect::{BodyApi, HostFormCall};
use patina_sema::thir::Expr;

/// The target of `requests.send` in the prelude [A7, P6; items-screens-1].
pub const REQUEST_SEND: &str = "guest:client.request";
/// `Loot.roll(table)`'s target: a list of stacks, given the call's place [B7; blocks-1b].
pub const LOOT_ROLL: &str = patina_sema::check::LOOT_ROLL;
/// `analytics.emit("name", key: value, …)`'s target: its fields are the call's own
/// labelled arguments [TIER-2 A4].
pub const ANALYTICS_EMIT: &str = "guest:analytics.emit";
/// `world.spawn`: with `with:`, its new thing's first values [TIER-2 D6; reach].
pub const SPAWN: &str = "guest:spawn";
/// The targets of `open_screen` in the prelude start so [C5; items-screens-1].
pub const SCREEN_OPEN: &str = "guest:screen.open";

/// The form `call` is, checked: `None` for a member that is no form of Manifold's
/// (none is: the profile lists only these).
pub fn check(api: &mut BodyApi<'_>, call: HostFormCall<'_>) -> Option<Expr> {
    Some(match call.member.target.as_deref() {
        // `requests.send(AuctionHouse.buy, …)`: its values are the request's
        // [A7, P6; items-screens-1].
        Some(REQUEST_SEND) => requests::request_send(api, call),
        // `Loot.roll(@game:bloom_pick)`: a list of the stacks rolled, given the
        // call's place [B7; blocks-1b].
        Some(LOOT_ROLL) => analytics::loot_roll(api, call),
        // `analytics.emit("wave.end", wave: 3)`: each labelled value a field
        // [TIER-2 A4].
        Some(ANALYTICS_EMIT) => analytics::analytics_emit(api, call),
        // `world.spawn(glitch, at: p, with: Bug(speed: 2.0))`: the thing's first
        // values [TIER-2 D6; reach].
        Some(SPAWN) => spawn::spawn_form(api, call),
        // `player.open_screen(@game:auction, on: house)`: what the screen is about
        // [C5; items-screens-1].
        Some(t) if t.starts_with(SCREEN_OPEN) => screens::screen_open(api, call),
        _ => return None,
    })
}

/// A diagnostic, built where it is reported: the forms' messages keep the checker's
/// shape (`report(diag(|| …))`) they were written in.
fn diag(build: impl FnOnce() -> Diagnostic) -> Diagnostic {
    build()
}
