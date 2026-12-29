//! Mods working together on a host built by the generic backend (`host.json`'s
//! `guest.mods`): a call into another mod's function, a call through a trait another
//! mod's unit offers, finding what offers a trait, and `if mod`.
//!
//! **The call ABI.** A call between mods names its target by two ids, each an
//! FNV-1a hash ([`unit_id`], [`function_id`], [`method_id`]), and carries its
//! arguments and its answer as patina-wire 1 bytes (`docs/reference/value-encoding.md`),
//! which the host never reads:
//!
//! - the caller's module calls the host's `guest.mods.call(unit, function, handle,
//!   args) -> result<list<u8>, list<u8>>`;
//! - the host routes it by `unit` to the mod that serves it ([`Router`]) and calls
//!   that mod's `guest.mods.serve` export, the same shape;
//! - the callee runs the function in a run of its own: its frames made, the
//!   function called, and, when it returned, what it raised heard, its persisted vars
//!   saved and its state kept; when it failed, nothing of the run is kept, and the
//!   answer is `err` with the error's value. The caller reads the answer as the call's
//!   result, or as its failure, which undoes only that call;
//! - the callee's run is a transaction inside the caller's ([`super::transactions`],
//!   which a host that carries calls names): what it changed is kept only as long
//!   as the caller's run is. When the caller, or a call that can fail around the
//!   call, fails afterwards, or the run faults, the host undoes the callee's changes
//!   with the caller's own (`docs/decisions.md`, Failure).
//!
//! **What each mod says of itself.** A linked mod's [`CallTable`] lists what it
//! serves (each function with its ids and [signature](patina_wire::signature)), the
//! calls it makes into other mods, and the traits its units offer. The generic link
//! writes it in the component's custom section [`SECTION`] and gives it in
//! [`super::GenericLinked::calls`]. A host registers each mod's table with the mod's
//! declared dependencies ([`Router::register`]), which refuses a mod that calls a
//! mod it doesn't declare, a dependency that isn't loaded (unless optional), and a
//! function whose signature differs from the one it was built against.
//!
//! **Defaults.** A trait's default runs in the trait's mod ([`patina_sema::defaults`]).
//! That mod serves each as a `default` line, by the trait's [`find_id`] and the
//! function's [`method_id`]; an offerer that leaves the function out serves nothing
//! for it. The host routes a call of it to the default, the offering thing put
//! before the call's arguments as the default's receiver ([`Router::route`]), or,
//! when the default's mod is the one calling, answers [`NOT_SERVED`] and the caller
//! runs its default itself.
//!
//! **Struct values** (`guest.mods.call-struct`). A struct crosses to another mod as
//! a trait value keyed by the mod that declares it (`<namespace>::<Name>`, its fields
//! after their length; [`crate::wire::with_keyed_traits`]). A call through the trait
//! on one whose struct the calling mod doesn't have goes through the host's
//! `call-struct(key, function, args)`, its arguments the struct's fields (their length
//! first) and then the call's. The struct's mod serves each function its struct
//! offers through `serve`, by the struct's [`struct_offer_id`] and the function's
//! [`method_id`] (a `serve` line, and a `struct` line naming the trait the struct
//! offers). A function the struct leaves out runs the trait's mod's default for a
//! value (a `default` line by the trait's [`value_default_id`]), the value, keyed,
//! as its receiver ([`Router::route_struct`]); when that mod is the one calling, the
//! host answers [`NOT_SERVED`] and it runs the default itself.
//!
//! **Re-entry.** A mod already running (the one whose run made the call, or one
//! further out) can't be called again: the host refuses the call, which traps the
//! caller ([`Router::enter`]). So a call into another mod never touches the caller's
//! state, and the caller's frames stay where they are across it. A struct's function and
//! a trait's default for a value touch no mod's state, so a host runs one on a spare
//! instance of a mod already running ([`Router::enter_routed`]).
//!
//! **Fuel and traps.** A call is a nested run inside the caller's, on the host's
//! one store: its fuel is the run's. A callee that traps traps the caller, and the
//! run that started it all ends there, as a fault does.

mod abi;
mod carriers;
mod glue;
mod load;
mod router;
mod waiting;

pub use abi::{CallAbi, OwnOffers};
pub(super) use glue::glue_fns;
pub use load::ModCalls;
pub(super) use load::mod_calls;
pub use router::{Hearer, Routed, Router, SPARES};
pub use waiting::{ANSWER_KEY, CURRENT_TASK, SIGNAL, waiting_fns};

use patina_sema::{HostPrelude, Ty, UnitSig};
use patina_wire::signature::{Signature, TraitShape, fnv1a};

use crate::wire::spell::spell;

/// The custom section of a mod's component that holds its [`CallTable`], as text.
pub const SECTION: &str = "patina:calls";

/// `patina.generic.call(unit i64, function i64, handle i64, args i32, len i32) -> (ok
/// i32, bytes i32, len i32)`: a call into another mod, through the host. `ok` is 1
/// when it returned (its result's bytes), 0 when it failed (its error's).
pub const CALL: &str = "patina.generic.call";
/// `patina.generic.call_struct(key i32, key_len i32, function i64, args i32, len i32)
/// -> (ok i32, bytes i32, len i32)`: a call through a trait value whose struct is
/// another mod's, through the host's `guest.mods.call-struct`, the struct keyed by
/// its mod. `ok` as [`CALL`]'s.
pub const CALL_STRUCT: &str = "patina.generic.call_struct";
/// `patina.generic.things(find i64, on_one i32, on i64) -> (rows i32, n i32)`: what
/// offers the trait `find` names, on handle `on` when `on_one`, else on every
/// handle: each row 16 bytes, the handle then the offering unit's id.
pub const THINGS: &str = "patina.generic.things";
/// `patina.generic.things_near(find i64, x f64, y f64, z f64, within f64) -> (rows
/// i32, n i32)`: what offers the trait `find` names within `within` metres of the
/// place, nearest first, its rows as [`THINGS`]' (`guest.mods.near`).
pub const THINGS_NEAR: &str = "patina.generic.things_near";
/// `patina.generic.serve(ctx i32, unit i64, function i64, handle i64, args i32, len
/// i32) -> (ok i32, bytes i32, len i32)`: the mod's own function another mod called,
/// run on the frames `ctx` (the serve export's run makes them). A pair of ids the mod
/// doesn't serve traps.
pub const SERVE: &str = "patina.generic.serve";
/// The answer to a call that names a trait's function its offerer leaves out, whose
/// default is the calling mod's own: a failure with no error's value (`err` of no
/// bytes), which no failure has, since an error's value is at least its case. The
/// caller runs its default itself, on the thing, since the host can't call back into
/// a mod that is running ([`Router::route`]; [`patina_sema::defaults`]).
pub const NOT_SERVED: &[u8] = &[];

/// A unit's id: the hash of its identity, `<mod>::<Unit>`, the mod named by its id
/// ([`patina_sema::unit_identity`], [`super::UnitNames`]).
pub fn unit_id(mod_id: &str, unit: &str) -> u64 {
    fnv(&patina_sema::unit_identity(mod_id, unit))
}

/// A unit's offer: the value a thing of it carries, so the id the host lists it by
/// for a trait it offers (the table's `offer` lines) and serves that trait's
/// functions by. The `fnv1a` of the unit's key (`game:door`), as the checker gives
/// `self` passed where a trait the unit offers is wanted, so a thing the mod makes of
/// its own unit and one the host hands it are the same value. A unit the front keyed
/// no thing of (none named its key) is offered by its [`unit_id`].
pub fn offer_id(prelude: &HostPrelude, mod_id: &str, unit: &str) -> u64 {
    match prelude.unit_keys.get(unit) {
        Some(key) => patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET),
        None => unit_id(mod_id, unit),
    }
}

/// The FNV-1a hash of `text`: every id of the call ABI.
fn fnv(text: &str) -> u64 {
    fnv1a(text.as_bytes())
}

/// A struct's key: `<namespace>::<Name>`, keyed by the mod that declares it, as a
/// trait value of it crosses to another mod ([`crate::wire::with_keyed_traits`]).
pub fn struct_key(prelude: &HostPrelude, name: &str) -> String {
    format!(
        "{}::{}",
        prelude.key_ns(prelude.mod_of(name)),
        HostPrelude::bare(name)
    )
}

/// The unit a struct's functions are served under: the hash of `<key>#struct`
/// ([`struct_key`]), whose mod serves each function the struct offers.
pub fn struct_offer_id(key: &str) -> u64 {
    fnv(&format!("{key}#struct"))
}

/// The unit a trait's defaults for a struct's value are served under: the hash of
/// the trait's [`find_id`] and `#value-default`, so a mod built against another shape
/// of the trait serves none of them to it.
pub fn value_default_id(find: u64) -> u64 {
    fnv(&format!("{find:016x}#value-default"))
}

/// A unit function's id: the hash of `<mod>::<Unit>.<fn>`.
pub fn function_id(mod_id: &str, qualified: &str) -> u64 {
    fnv1a(format!("{mod_id}::{qualified}").as_bytes())
}

/// An event's id: the hash of `<mod>::<Unit>.<event>`, the mod named by its id and
/// the unit by its own name there. Another mod hears it by this id
/// ([`super::events`]).
pub fn event_id(mod_id: &str, unit: &str, event: &str) -> u64 {
    fnv(&format!("{mod_id}::{unit}.{event}"))
}

/// The id of an event the host fires (its profile's `surface.events`), as the mod
/// tells the host it was fired so its handlers are run: the hash of its name
/// (`host:knock`).
pub fn fired_event_id(name: &str) -> u64 {
    fnv(&patina_sema::host_event_name(name))
}

/// A handler's id for one event it hears (`event`, the id the event is told by):
/// what the host gives the mod's `hear` to run it. The hash of the mod, the handler
/// (its qualified name and its place among its unit's handlers) and the event: a
/// handler of a trait's event hears several, each with values of its own.
pub fn handler_id(mod_id: &str, (handler, at): (&str, usize), event: u64) -> u64 {
    fnv(&format!("{mod_id}::{handler}#handler.{at}.{event:016x}"))
}

/// A trait's event's id: the hash of the trait's [`find_id`] and the event's name.
/// Every offerer of the trait raises the event under it, whichever mod it is in, and
/// every mod that hears the event through the trait hears it by it; a mod built
/// against another shape of the trait hears none of its offerers' raises.
pub fn trait_event_id(find: u64, event: &str) -> u64 {
    fnv(&format!("{find:016x}#event.{event}"))
}

/// The signature of event `name` carrying `values`: what the mod that raises it and
/// the mods that hear it agree on, as a call's signature is.
pub fn event_signature(prelude: &HostPrelude, name: &str, values: &[Ty]) -> u64 {
    let spelled: Vec<String> = values.iter().map(|t| spelled(prelude, *t)).collect();
    let spelled: Vec<&str> = spelled.iter().map(String::as_str).collect();
    TraitShape::new().event(name, &spelled).hash()
}

/// The hash a call's [`signature`] is kept by in a [`CallTable`]: a function that
/// waits is marked, so a mod built against a function that doesn't wait never
/// calls one that does, whose answer comes later.
pub fn call_signature(sig: &Signature, waits: bool) -> u64 {
    match waits {
        false => sig.hash(),
        true => fnv(&format!("{} waits", sig.text())),
    }
}

/// A trait function's id: the hash of `<trait's mod>::<Trait>::<fn>`, whichever
/// mod's unit offers it.
pub fn method_id(trait_key: &str, method: &str) -> u64 {
    fnv1a(format!("{trait_key}::{method}").as_bytes())
}

/// A trait's key: `<trait's mod>::<Trait>`.
pub fn trait_key(prelude: &HostPrelude, t: u16) -> String {
    let name = &prelude.traits[t as usize].name;
    format!("{}::{}", prelude.mod_of(name), HostPrelude::bare(name))
}

/// What a find by trait names: the hash of the trait's key and its shape (each of
/// its functions' signatures and its events), so a mod built against another shape
/// of the trait finds nothing (`docs/reference/signatures.md`, "Trait shapes").
pub fn find_id(prelude: &HostPrelude, t: u16) -> u64 {
    let tr = &prelude.traits[t as usize];
    let mut shape = TraitShape::new();
    for f in &tr.fns {
        let params: Vec<Ty> = f.params.iter().map(|(_, t)| *t).collect();
        shape = shape.function(&signature(prelude, &f.name, &params, f.ret, f.fails));
    }
    for e in &tr.events {
        let values: Vec<String> = e.params.iter().map(|(_, t)| spelled(prelude, *t)).collect();
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        shape = shape.event(&e.name, &values);
    }
    shape.keyed_hash(&trait_key(prelude, t))
}

/// A type's spelling in a signature, as the generic backend spells it: the core's
/// grammar alone.
fn spelled(prelude: &HostPrelude, ty: Ty) -> String {
    spell(ty, prelude, &|_| None)
}

/// The signature of function `name` of `params` giving `ret` and failing with
/// `fails`: what caller and callee agree on.
pub fn signature(
    prelude: &HostPrelude,
    name: &str,
    params: &[Ty],
    ret: Ty,
    fails: Option<Ty>,
) -> Signature {
    let mut sig = Signature::new(name);
    for p in params {
        sig = sig.param(&spelled(prelude, *p));
    }
    sig = sig.returns(&spelled(prelude, ret));
    if let Some(e) = fails {
        sig = sig.fails(&spelled(prelude, e));
    }
    sig
}

/// One function a mod serves: its unit's and its own id, its signature's hash, and
/// its name (`belts::Belt.fast`, or `belts::Belt offers beltworks::Fast::fast`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    pub unit: u64,
    pub function: u64,
    pub signature: u64,
    pub name: String,
}

/// One function of another mod a mod calls by name: the mod, the ids, the
/// signature it was built against, and the name (`belts::Belt.fast`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Called {
    pub module: String,
    pub unit: u64,
    pub function: u64,
    pub signature: u64,
    pub name: String,
}

/// One trait a mod's unit offers: the unit's id, the trait's [`find_id`], and its
/// key, for messages. In a `struct` line, one a struct offers: the struct's
/// [`struct_offer_id`], the trait's [`find_id`], and the struct's [`struct_key`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub unit: u64,
    pub find: u64,
    pub trait_key: String,
}

/// One event of a mod's own that other mods may hear: its id ([`event_id`]), its
/// values' [`event_signature`], and its name (`bank::Bank.paid`). One `of_trait` is
/// an event a unit raises as a trait's (a `raise-trait` line): its id the trait's
/// [`trait_event_id`], its bytes the raising thing's before the event's values, and
/// its name the unit's event's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raises {
    pub event: u64,
    pub signature: u64,
    pub name: String,
    pub of_trait: bool,
}

/// One event of another mod that a mod hears: that mod, the event's id, the
/// signature it was built against, and the name. One `of_trait` is a trait's event,
/// heard from whatever offers the trait (a `hear-trait` line): its mod the trait's,
/// its id the trait's [`trait_event_id`], and its name `<trait key>.<event>`. One
/// for each handler: `handler` is its [`handler_id`], and `by` its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hears {
    pub module: String,
    pub event: u64,
    pub signature: u64,
    pub name: String,
    pub of_trait: bool,
    pub handler: u64,
    pub by: String,
}

/// One event of the mod's own, or of the host's, that a handler of the mod's hears:
/// the event's id, the handler's [`handler_id`] and its name (`Bell.door.opened`),
/// and the event's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HearsOwn {
    pub event: u64,
    pub handler: u64,
    pub by: String,
    pub name: String,
}

/// What a linked mod serves, calls and offers, and the events it tells other mods
/// and hears of theirs: what a host reads to route calls and events between mods
/// ([`Router`]). Written as text, one line each:
///
/// ```text
/// serve <unit> <function> <signature> <name>
/// own <unit> <function> <signature> <name>
/// default <find> <method> <signature> <name>
/// call <mod> <unit> <function> <signature> <name>
/// offer <unit> <find> <trait key>
/// struct <unit> <find> <struct key>
/// raise <event> <signature> <name>
/// raise-trait <event> <signature> <name>
/// hear-own <event> <handler> <handler's name> <name>
/// hear <mod> <event> <signature> <handler> <handler's name> <name>
/// hear-trait <mod> <event> <signature> <handler> <handler's name> <name>
/// ```
///
/// each id sixteen hex digits. An `own` line is a function of the mod's own that
/// its code calls onto another carrier's unit, through the host, on a host that keeps
/// instances ([`CallAbi::carrier_fns`]): served only to the mod itself
/// ([`Router::route`]). A `default` line is a trait's default the mod serves for an
/// offerer that leaves the function out: its unit the trait's [`find_id`], its
/// function the [`method_id`], and its first parameter the receiver; one for a
/// struct's value has the trait's [`value_default_id`] for its unit. A `struct` line
/// is a struct of the mod's that offers a trait other mods name, by its
/// [`struct_offer_id`], the trait's [`find_id`] and the struct's [`struct_key`]: what
/// a call of a function it leaves out is routed by ([`Router::route_struct`]). A
/// struct is no thing: finding by trait lists none. An `offer` line is any trait a
/// unit of the mod offers, `pub` or not: a find by a trait no other mod names is the
/// mod's own, and finds its own units through the host as any find does. The
/// `-trait` lines are the events units raise as a trait's and those the mod hears
/// through a trait ([`Raises`], [`Hears`]). There is a `hear` line of its kind for each
/// handler of each event, in the order the handlers run: a `hear-own` line's event is
/// one the mod itself tells, its own unit's or one the host fired at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallTable {
    pub serves: Vec<Served>,
    pub owns: Vec<Served>,
    pub defaults: Vec<Served>,
    pub calls: Vec<Called>,
    pub offers: Vec<Offer>,
    /// The mod's structs that offer a trait other mods name: each one's
    /// [`struct_offer_id`], the trait's [`find_id`], and its [`struct_key`].
    pub structs: Vec<Offer>,
    pub raises: Vec<Raises>,
    pub hears_own: Vec<HearsOwn>,
    pub hears: Vec<Hears>,
}

impl CallTable {
    /// The table as text ([`SECTION`]'s).
    pub fn write(&self) -> String {
        let mut out = String::new();
        for s in &self.serves {
            out.push_str(&format!(
                "serve {:016x} {:016x} {:016x} {}\n",
                s.unit, s.function, s.signature, s.name
            ));
        }
        for s in &self.owns {
            out.push_str(&format!(
                "own {:016x} {:016x} {:016x} {}\n",
                s.unit, s.function, s.signature, s.name
            ));
        }
        for s in &self.defaults {
            out.push_str(&format!(
                "default {:016x} {:016x} {:016x} {}\n",
                s.unit, s.function, s.signature, s.name
            ));
        }
        for c in &self.calls {
            out.push_str(&format!(
                "call {} {:016x} {:016x} {:016x} {}\n",
                c.module, c.unit, c.function, c.signature, c.name
            ));
        }
        for o in &self.offers {
            out.push_str(&format!(
                "offer {:016x} {:016x} {}\n",
                o.unit, o.find, o.trait_key
            ));
        }
        for o in &self.structs {
            out.push_str(&format!(
                "struct {:016x} {:016x} {}
",
                o.unit, o.find, o.trait_key
            ));
        }
        for r in &self.raises {
            let kind = if r.of_trait { "raise-trait" } else { "raise" };
            out.push_str(&format!(
                "{kind} {:016x} {:016x} {}\n",
                r.event, r.signature, r.name
            ));
        }
        for h in &self.hears_own {
            out.push_str(&format!(
                "hear-own {:016x} {:016x} {} {}\n",
                h.event, h.handler, h.by, h.name
            ));
        }
        for h in &self.hears {
            let kind = if h.of_trait { "hear-trait" } else { "hear" };
            out.push_str(&format!(
                "{kind} {} {:016x} {:016x} {:016x} {} {}\n",
                h.module, h.event, h.signature, h.handler, h.by, h.name
            ));
        }
        out
    }

    /// A table from its text; a line that isn't one of the eleven is refused.
    pub fn read(text: &str) -> Result<CallTable, String> {
        let mut t = CallTable::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let bad = || format!("a call table's line `{line}` isn't one");
            let id = |w: Option<&str>| {
                w.and_then(|w| u64::from_str_radix(w, 16).ok())
                    .ok_or_else(bad)
            };
            let mut words = line.splitn(2, ' ');
            let (kind, rest) = (words.next(), words.next().unwrap_or(""));
            match kind {
                Some(kind @ ("serve" | "own" | "default")) => {
                    let w: Vec<&str> = rest.splitn(4, ' ').collect();
                    let served = Served {
                        unit: id(w.first().copied())?,
                        function: id(w.get(1).copied())?,
                        signature: id(w.get(2).copied())?,
                        name: w.get(3).ok_or_else(bad)?.to_string(),
                    };
                    match kind {
                        "serve" => t.serves.push(served),
                        "own" => t.owns.push(served),
                        _ => t.defaults.push(served),
                    }
                }
                Some("call") => {
                    let w: Vec<&str> = rest.splitn(5, ' ').collect();
                    t.calls.push(Called {
                        module: w.first().ok_or_else(bad)?.to_string(),
                        unit: id(w.get(1).copied())?,
                        function: id(w.get(2).copied())?,
                        signature: id(w.get(3).copied())?,
                        name: w.get(4).ok_or_else(bad)?.to_string(),
                    });
                }
                Some(kind @ ("offer" | "struct")) => {
                    let w: Vec<&str> = rest.splitn(3, ' ').collect();
                    let offer = Offer {
                        unit: id(w.first().copied())?,
                        find: id(w.get(1).copied())?,
                        trait_key: w.get(2).ok_or_else(bad)?.to_string(),
                    };
                    match kind {
                        "offer" => t.offers.push(offer),
                        _ => t.structs.push(offer),
                    }
                }
                Some(kind @ ("raise" | "raise-trait")) => {
                    let w: Vec<&str> = rest.splitn(3, ' ').collect();
                    t.raises.push(Raises {
                        event: id(w.first().copied())?,
                        signature: id(w.get(1).copied())?,
                        name: w.get(2).ok_or_else(bad)?.to_string(),
                        of_trait: kind == "raise-trait",
                    });
                }
                Some("hear-own") => {
                    let w: Vec<&str> = rest.splitn(4, ' ').collect();
                    t.hears_own.push(HearsOwn {
                        event: id(w.first().copied())?,
                        handler: id(w.get(1).copied())?,
                        by: w.get(2).ok_or_else(bad)?.to_string(),
                        name: w.get(3).ok_or_else(bad)?.to_string(),
                    });
                }
                Some(kind @ ("hear" | "hear-trait")) => {
                    let w: Vec<&str> = rest.splitn(6, ' ').collect();
                    t.hears.push(Hears {
                        module: w.first().ok_or_else(bad)?.to_string(),
                        event: id(w.get(1).copied())?,
                        signature: id(w.get(2).copied())?,
                        handler: id(w.get(3).copied())?,
                        by: w.get(4).ok_or_else(bad)?.to_string(),
                        name: w.get(5).ok_or_else(bad)?.to_string(),
                        of_trait: kind == "hear-trait",
                    });
                }
                _ => return Err(bad()),
            }
        }
        Ok(t)
    }

    /// The table a component carries in [`SECTION`], if it carries one.
    pub fn from_component(component: &[u8]) -> Result<Option<CallTable>, String> {
        match patina_wasm::sections::custom_section(component, SECTION) {
            None => Ok(None),
            Some(bytes) => {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| format!("the `{SECTION}` section isn't text"))?;
                CallTable::read(text).map(Some)
            }
        }
    }
}

/// Whether `f` of unit `u` is one another mod may call by name: a `pub fn` of a
/// `pub` unit that isn't `internal`, or the getter of a `pub var` or `pub let`;
/// that isn't a handler's; whose values cross ([`HostPrelude::not_callable`]). One
/// that waits only when the host carries answers between runs (`answers`), and
/// then as [`patina_sema::waiting::served`] says: it answers from a task
/// ([`waiting`]).
pub fn served(prelude: &HostPrelude, u: &UnitSig, f: &patina_sema::FnSig, answers: bool) -> bool {
    use patina_sema::Got;
    if !u.public || !u.is_attached() || u.foreign.is_some() {
        return false;
    }
    let named = match f.getter {
        None => f.public && !f.internal,
        Some(Got::Var(i)) => u.vars.get(i).is_some_and(|v| v.public),
        Some(Got::Setting(i)) => u.settings.get(i).is_some_and(|s| s.public),
        Some(_) => false,
    };
    named
        && (!f.waits || (answers && patina_sema::waiting::served(u, f)))
        && f.of_handler.is_none()
        && f.timer.is_none()
        && prelude.not_callable(f).is_none()
}
