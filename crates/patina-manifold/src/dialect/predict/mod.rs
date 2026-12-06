//! Predicted code (decisions, "Input and prediction": P2, P3): what a `predicted on`
//! handler may do outside `server { }`, checked over typed bodies, and where its
//! code makes the effects the engine predicts and compares.
//!
//! A handler is checked directly; a function it calls is checked through a summary of
//! its body (what it does that the player's machine can't, and the effects it makes),
//! worked out for every function of the mod and closed over the calls between them,
//! as which functions wait is ([`patina_sema::items::mark_waits`]). So a call to a needed
//! component's `start_for` is safe because `start_for` only starts a reaction
//! cooldown, and a call to a function that reads a plain var is an error at the call,
//! naming the line in the function.
//!
//! The rules, outside `server { }`:
//!
//! - reading a plain `var` (only the server has it) is an error;
//! - changing a plain `var` is an error, and so is changing a synced var inside
//!   `server { }` (the player's machine skips the block, so the two would disagree);
//! - a host binding whose `predicted` class is `server` is an error, with a fix that
//!   wraps the line in `server { }`; `route` and `read` are allowed;
//! - a call on another entity, `emit`, `start`, amounts and `wait` are errors;
//! - a local declared outside `server { }` may not be set inside it;
//! - `aim` is read only in a predicted handler.
//!
//! The pass is in three parts: [`walk`] reads one body for what it does, [`summaries`]
//! sums up each function and closes the sums over the calls between them, and
//! [`handlers`] checks each handler against what it does and what it calls.

mod handlers;
mod summaries;
mod walk;

use std::collections::BTreeMap;

use patina_syntax::TextRange;

use patina_sema::diag::Diagnostic;
use patina_sema::dialect::HandlerEffects;
use patina_sema::items::{ComponentSig, snake};
use patina_sema::prelude::HostPrelude;
use patina_sema::thir::TypedBody;

use walk::{Pass, Whose};

/// Which body of a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Handler(usize),
    Fn(usize),
    Other,
}

/// What predicted code can't do that a function does: the first such thing, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unsafe {
    what: String,
    file: String,
    range: TextRange,
}

#[derive(Clone, Debug, Default)]
struct Summary {
    unsafe_: Option<Unsafe>,
    /// The first call it makes through a trait, itself or through what it calls:
    /// the server's, so another mod's predicted code doesn't call it.
    through_trait: Option<Unsafe>,
    /// The first synced var its code changes, itself or through what it calls:
    /// fine in predicted code, a disagreement inside `server { }` (which only the
    /// server runs).
    synced: Option<Unsafe>,
    /// The effects its own code makes: kind, key, field.
    effects: Vec<(u8, String, u32)>,
    /// The functions of the mod it calls (outside `server { }`).
    calls: Vec<(usize, usize, Vec<Whose>, TextRange)>,
    /// The file its body is in.
    file: String,
    /// The parameters it asks the press's reaction for something on
    /// (`user.start_cooldown(…)`, or `start(…)` on the `self` of `extend Motions`):
    /// fine when what is passed there is the handler's own body.
    on_params: Vec<usize>,
    /// The first `aim` it reads, itself or through what it calls: only a predicted
    /// handler has one (P0842 at a call from any other body).
    aims: Option<Unsafe>,
}

/// The part a var lives in and its field there: `(patina-frost:frost_staff--public, 0)`.
pub fn var_field(mod_id: &str, c: &ComponentSig, var: usize) -> (String, u32) {
    let audience = c.vars[var].audience;
    let base = snake(&c.name);
    let key = match audience.part_suffix() {
        Some(s) => format!("{mod_id}:{base}--{s}"),
        None => format!("{mod_id}:{base}"),
    };
    let field = c.vars[..var]
        .iter()
        .filter(|v| v.audience == audience)
        .count() as u32;
    (key, field)
}

/// An asset kind as a sentence names one: `loot_table` is "a loot table".
fn a_kind(kind: &str) -> String {
    let words = kind.replace('_', " ");
    let an = words.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {words}", if an { "an" } else { "a" })
}

/// The cooldown key the host keeps for the `key` a mod's code names: the mod's own
/// namespace, so two mods' "recharge" never share a cooldown. A key the code
/// already wrote in its mod's names is that key (`"game:recharge"` in mod `game`
/// is `"recharge"`).
///
/// This is the host's rule (the engine's `scoped_cooldown_key`), which the host
/// applies to every key it is handed; an effect record carries its result, the
/// string the host uses. Applying it twice changes nothing.
pub fn cooldown_key(mod_id: &str, key: &str) -> String {
    match key.strip_prefix(mod_id) {
        Some(rest) if rest.starts_with(':') => key.to_string(),
        _ => format!("{mod_id}:{key}"),
    }
}

thread_local! {
    /// The component whose body is being walked (its vars' audiences).
    static CURRENT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What [`check`] gives: its diagnostics, each predicted handler's effects, and
/// which of the mod's functions predicted code in another mod may call, by component
/// and function index [K3; base-lib-4].
pub type Checked = (
    Vec<Diagnostic>,
    Vec<HandlerEffects>,
    BTreeMap<(usize, usize), patina_sema::items::Predictable>,
);

/// One body to check.
pub struct BodyIn<'a> {
    pub component: usize,
    pub which: Which,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// Check the mod's predicted handlers and find their effects (module docs).
pub fn check(
    components: &[ComponentSig],
    prelude: &HostPrelude,
    mod_id: &str,
    bodies: &[BodyIn<'_>],
    texts: &BTreeMap<String, String>,
) -> Checked {
    let pass = Pass {
        components,
        prelude,
        mod_id,
    };
    let summaries = summaries::of_functions(&pass, bodies);
    let predictable = summaries::predictable(&summaries, components);
    let (diags, effects) = handlers::check(&pass, bodies, &summaries, texts);
    (diags, effects, predictable)
}
