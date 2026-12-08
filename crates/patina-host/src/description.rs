//! The host description (`host.json`): the authority for every host name a script
//! uses. Built-in types and their members, events with their channel and payload, the
//! effect class, sides and call modes of every host function, the features the host
//! offers, and its surface profile: the words it adds to the language
//! ([`crate::surface`]).

use std::collections::BTreeMap;

use serde_json::Value as Json;

use crate::surface::SurfaceProfile;

/// What a host function does to the world (guest-runtime §1.2, script-host-access §1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    Staged,
    Journaled,
    Undoable,
    Kept,
    Other,
}

impl Effect {
    fn parse(s: &str) -> Effect {
        match s {
            "read" => Effect::Read,
            "staged" => Effect::Staged,
            "journaled" => Effect::Journaled,
            "undoable" => Effect::Undoable,
            "kept" => Effect::Kept,
            _ => Effect::Other,
        }
    }

    /// Whether code that "computes only" (H3) may call it.
    pub fn computes_only(self) -> bool {
        matches!(self, Effect::Read | Effect::Kept)
    }
}

/// One member of a built-in type: a host function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// `manifold:entity/messages#tell`; for an op, the function that submits it.
    pub function: String,
    /// For an op: the op record (`EntityOp::Despawn`); empty otherwise.
    pub record: String,
    pub effect: Effect,
    /// `server`, `client` or `both`.
    pub sides: String,
    pub call_modes: Vec<String>,
    /// What code under the rollback modifier may do with it, in the host's words
    /// (`host.json`'s `rollback`: Manifold's `route`, `read` or `server`, which its
    /// dialect reads); empty from a host that doesn't say.
    pub rollback: String,
    /// The host may refuse the call (`"refuses": true`): its function answers a
    /// WIT `result` whose error is the host's reason, a `string`, and a refusal
    /// ends the run at the call's line, saying what was refused and why. A member
    /// the host never refuses answers its value alone.
    pub refuses: bool,
}

/// An event a built-in type raises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Its bit in the channel's subscription mask (and its variant index there).
    pub bit: u32,
    /// `entity` or `host`.
    pub channel: String,
    /// `EntityEvent::Interacted`.
    pub payload: String,
    /// The payload schema's name (`entity-events`).
    pub schema: String,
}

/// One of the host's built-in types (`Player`, `World`): its functions and the events
/// it raises.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostType {
    pub members: BTreeMap<String, Member>,
    pub events: BTreeMap<String, Event>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostDescription {
    pub contract_version: String,
    pub contract_hash: String,
    /// The host's built-in types, by name: `host.json`'s `types`.
    pub types: BTreeMap<String, HostType>,
    /// The words the host adds to the language (`host.json`'s `surface`): empty
    /// when it adds none.
    pub surface: SurfaceProfile,
    pub features: BTreeMap<String, bool>,
    /// Each asset type a script names, and the registry an asset reference of
    /// that type resolves in (`sound` → `manifold-audio:sound-event`).
    pub assets: BTreeMap<String, String>,
    /// For each asset kind, whether the local machine knows its registry too, so
    /// code under the rollback modifier resolves an asset of that kind alike on both
    /// machines (`host.json`'s `assets_rollback`). `None` when the description has
    /// no such table: then only the authority resolves any.
    pub rollback_assets: Option<BTreeMap<String, bool>>,
    /// What the host says of brain hooks (`exports.brain_hooks`, E10, E12); `None`
    /// from a host that publishes no tables.
    pub brain_hooks: Option<BrainHooks>,
    /// The bridged resources a mod's system may read, by name (`frame_clock`):
    /// empty from a host that publishes none (client for rung 14, E3).
    pub resources: BTreeMap<String, Resource>,
    /// What a mod's component is to a host built by the generic backend
    /// (`host.json`'s `guest`): `None` from a host whose backend says that itself.
    pub guest: Option<Guest>,
}

/// The component a host built by the generic backend loads (`host.json`'s
/// `guest`): the WIT world it targets, and the export the host runs a mod's code
/// through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guest {
    /// The world, as `package/world` (`toy:host/toy-guest`; the package's version
    /// may follow, `toy:host/toy-guest@0.1.0`).
    pub world: String,
    /// The world's exported function the host calls to run a body:
    /// `func(entry: string) -> s64`, given the body's qualified name
    /// (`Greeter.start`); `func(entry: string, handle: u64) -> s64` for a host that
    /// keeps [`Guest::instances`], given the handle the body runs for too.
    pub entry: String,
    /// The host member the core's `print(…)` writes its line through, by its
    /// prelude target (`Console.print`, a member that takes one `string`); `None`
    /// for a host with nowhere to print, whose mods can't link a `print`.
    pub print: Option<String>,
    /// How the host keeps the vars a persist modifier marks
    /// ([`crate::surface::ModifierClass::Persist`]); `None` for a host that keeps
    /// none, whose mods can't link such a var.
    pub persist: Option<GuestPersist>,
    /// How the host keeps each unit's state for each of its handles, when it runs
    /// many copies of a unit (one per entity); `None` for a host whose units are
    /// singletons, whose state the module keeps itself.
    pub instances: Option<GuestInstances>,
    /// How the host resumes paused calls (`wait`, `wait first`, `start`); `None` for
    /// a host that resumes none, whose mods can't link code that waits.
    pub tasks: Option<GuestTasks>,
    /// The two exports a host of singletons saves and loads the module's whole state
    /// through; `None` for a host that doesn't (a host of instances holds every
    /// unit's state already, and names none).
    pub snapshot: Option<GuestSnapshot>,
    /// The world's export the host fires the events of its `surface.events`
    /// through: `func(event: string, payload: list<u8>)`, or `func(event: string,
    /// handle: u64, payload: list<u8>)` on a host that keeps instances, the payload
    /// the event's values as bytes (`patina_link::generic::Payload`). `None` for a
    /// host that fires no events.
    pub fire: Option<String>,
    /// How mods running together reach each other (`host.json`'s `guest.mods`):
    /// calls between them, whether one is loaded, and who offers a trait. `None`
    /// for a host that runs each mod alone.
    pub mods: Option<GuestMods>,
    /// The host's seeded draw `random(…)` takes its numbers from (`host.json`'s
    /// `guest.random`, as `interface#function`): `func(site: u64, subject: u64, low:
    /// s64, high: s64) -> s64`, a whole number from `low` to `high`, both in, for the
    /// call's site (a hash of its place in the mod's code) and the run's subject (its
    /// handle). `None` for a host that draws no numbers, whose mods can't call
    /// `random`.
    pub random: Option<String>,
    /// Where a run that faults says why before it traps (`host.json`'s
    /// `guest.fault`, as `interface#function`): `func(why: string)`, given the fault's
    /// file and line and its reason, with the values it names (`scripts/bank.pta:9:
    /// split of 10 from a value that holds 5`). `None` for a host that hears only the
    /// trap.
    pub fault: Option<String>,
    /// How the host finds carriers (`host.json`'s `guest.find`): every carrier of a
    /// unit, and those near a place. `None` for a host that finds none.
    pub find: Option<GuestFind>,
    /// The host's transactions (`host.json`'s `guest.transactions`, an interface
    /// as `package/interface`, `toy:host/transactions`): every run is one, and so is
    /// a call within it that can fail, and what a transaction undone changed the host
    /// puts back. Its functions: `begin`, `func()`, and `end`, `func(keep: bool) ->
    /// bool`, false when the host refused to keep the outermost (its ledger's run
    /// still holds a value), as `patina_link::generic::transactions` checks. A host
    /// with a ledger, or that carries calls between mods, names it; `None` for one
    /// whose runs change nothing past the mod's own state.
    pub transactions: Option<String>,
    /// The host's ledger (`host.json`'s `guest.ledger`, an interface as
    /// `package/interface`, `toy:host/ledger`): where conserved amounts and the
    /// unique values a var keeps are kept, by cell, changed by a run as part of its
    /// transaction (`guest.transactions`, which a host with a ledger names). Its
    /// functions, by name: `mint`, `take`, `put`, `value`, `split`, `merge`, `burn`
    /// and `held-value`, each of the shape `patina_link::generic::ledger` checks.
    /// `None` for a host that keeps none, whose mods can't declare an amount or keep
    /// a unique value in a var.
    pub ledger: Option<String>,
}

/// How a host built by the generic backend finds carriers (`host.json`'s
/// `guest.find`), each member as `interface#function` (the contract's version added
/// as a member's is):
///
/// - `all`, `func(unit: string) -> list<u64>`: every handle that carries the unit,
///   in the order the host lists them, which `world.all(Unit)` and `world.count`
///   find;
/// - `near`, `func(unit: string, x: f64, y: f64, z: f64, within: f64) -> list<u64>`:
///   every handle that carries the unit within `within` of the place `(x, y, z)`,
///   nearest first, which `world.all(Unit, within:, of:)` and `nearby` find (the
///   place being the host's `Vec3`, three floats).
///
/// A host of singletons names them too: its units' one copy is on the carriers it
/// lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestFind {
    /// The host's function that lists every carrier of a unit.
    pub all: Option<String>,
    /// The host's function that lists the carriers of a unit near a place.
    pub near: Option<String>,
}

/// How a host built by the generic backend lets mods work together (`host.json`'s
/// `guest.mods`), each member as `interface#function` (the contract's version added
/// as a member's is), or an export's name:
///
/// - `call`, the host's function a mod calls another mod's function through:
///   `func(unit: u64, function: u64, handle: u64, args: list<u8>) -> result<list<u8>,
///   list<u8>>`, the arguments and the answer in patina-wire 1; `err` is the error
///   a function that `fails` failed with;
/// - `serve`, the world's export the host calls a mod's function through, the same
///   shape: the host routes a `call` by its unit to the mod that serves it;
/// - `loaded`, the host's `func(name: string) -> bool`, which `if mod name` asks;
/// - `things`, the host's `func(find: u64, on: option<u64>) -> list<tuple<u64,
///   u64>>`: the handle and the offering unit of everything that offers the trait
///   `find` names, on one handle or on all, which `world.all(Opens)` and
///   `other.Opens?` ask.
///
/// - `raise`, the host's `func(event: u64, handle: u64, payload: list<u8>)`: an
///   event a mod's unit raised that other mods may hear (a `pub` event of a `pub`
///   unit), its values in patina-wire 1, told after the run's own handlers heard it;
/// - `hear`, the world's export of the same shape the host tells a mod another
///   mod's event through, after the run that raised it: a run of its own, in which
///   the mod's handlers of the event hear it.
///
/// `call` and `serve` go together, and `things` needs them: a thing is called
/// through the host. `raise` and `hear` go together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestMods {
    /// The host's function a call into another mod goes through.
    pub call: Option<String>,
    /// The world's export a call into this mod comes through.
    pub serve: Option<String>,
    /// The host's function that says whether a mod is loaded.
    pub loaded: Option<String>,
    /// The host's function that lists what offers a trait.
    pub things: Option<String>,
    /// The host's function that lists what offers a trait near a place, nearest
    /// first: `func(find: u64, x: f64, y: f64, z: f64, within: f64) ->
    /// list<tuple<u64, u64>>`, the place the prelude's `place` role.
    pub near: Option<String>,
    /// The host's function a mod tells an event other mods may hear through.
    pub raise: Option<String>,
    /// The world's export another mod's event comes into this mod through.
    pub hear: Option<String>,
}

/// How a host built by the generic backend resumes paused calls (`host.json`'s
/// `guest.tasks`). The module keeps each paused call with the state of the unit that
/// started it; the host keeps only the time and, per handle, when to resume next:
///
/// - `resume`, the world's export the host calls to run what is due: `func(now:
///   s64)`, or `func(handle: u64, now: s64)` on a host that keeps instances;
/// - `wake`, the host's function the module calls when a handle's earliest wake
///   changes: `func(at: s64)`, or `func(handle: u64, at: s64)`, `at` being `-1` when
///   nothing waits, `0` for the next resume, else the tick (as
///   `interface#function`, the contract's version added as a member's is);
/// - `rate`, how many of the host's ticks make a second: what `wait 2s` counts in;
/// - `cancel`, optionally, the prelude member that cancels a task (`Task.cancel`,
///   from `host fn Task.cancel() = "Task.cancel"`), which the backend answers itself;
/// - `signals`, optionally, how a paused call waits for an answer another run
///   gives ([`GuestSignals`]): a call of another mod's function that waits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestTasks {
    /// The world's export that resumes what is due.
    pub resume: String,
    /// The host's function told a handle's next wake.
    pub wake: String,
    /// The host's ticks a second.
    pub rate: u32,
    /// The prelude member that cancels a task, by its target.
    pub cancel: Option<String>,
    /// How answers reach paused calls in other runs.
    pub signals: Option<GuestSignals>,
}

/// How a paused call waits for an answer another run gives (`host.json`'s
/// `guest.tasks.signals`): a call of another mod's function that waits pauses on a
/// key, and the run that ends the callee's task sends the answer on that key. The
/// module keeps which keys its paused calls wait for; the host carries each answer
/// from the run that sent it to the handles that wait for its key:
///
/// - `send`, the host's `func(key: u64, payload: list<u8>)`: an answer, sent;
/// - `listen`, the host's `func(keys: list<u64>)` (`func(handle: u64, keys:
///   list<u64>)` on a host of instances): every key the handle's paused calls wait
///   for, told at the end of a run when the list changed, as `wake` is;
/// - `deliver`, the world's export `func(key: u64, payload: list<u8>)` (with the
///   handle first on a host of instances) the host hands an answer to a handle that
///   listens for its key through, after the run that sent it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestSignals {
    /// The host's function an answer is sent through.
    pub send: String,
    /// The host's function told the keys a handle waits for.
    pub listen: String,
    /// The world's export an answer comes in through.
    pub deliver: String,
}

/// The exports a host of singletons saves and loads a module's state through
/// (`host.json`'s `guest.snapshot`): `save: func() -> list<u8>` gives every unit's
/// vars and paused calls, and `load: func(state: list<u8>)` puts them into a fresh
/// instance of the same build (an empty list starts it fresh).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestSnapshot {
    /// The export that gives the state.
    pub save: String,
    /// The export that takes it.
    pub load: String,
}

/// How a host built by the generic backend keeps instances (`host.json`'s
/// `guest.instances`): a copy of each unit for each host handle it is attached to,
/// whose state the host holds as bytes the module encodes. Two WIT functions of the
/// host's, each as `interface#function` (`patina:bevy/instances#load`, the
/// contract's version added as a member's is):
///
/// - `load: func(unit: string, handle: u64) -> option<list<u8>>`: the unit's state
///   for the handle; an empty list for a unit just attached (it starts at its
///   starting values), `none` for a unit the handle doesn't carry;
/// - `save: func(unit: string, handle: u64, state: list<u8>)`: the unit's state
///   after a run that changed it.
///
/// Finding every carrier of a unit is `guest.find`'s ([`GuestFind`]).
///
/// A script reaches another handle's units through these too: `load` answers
/// whether a handle carries a unit and gives its state, and `save` takes what a
/// call onto it changed.
///
/// Attaching a unit is the host keeping an empty state for it; detaching is the
/// host dropping it. The module keeps nothing between runs.
///
/// `gone: true` says the host tells the paused calls when a carrier goes away: it
/// sends an answer with no values on the carrier's gone key
/// (`patina_ir::carrier_gone_key(handle)`, through `guest.tasks.signals`), and a
/// call waiting on that carrier's event ends with `none`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestInstances {
    /// The WIT function that gives a unit's state for a handle.
    pub load: String,
    /// The WIT function that keeps a unit's state for a handle.
    pub save: String,
    /// Whether the host sends a carrier's gone notice to the calls waiting on it
    /// (`guest.instances.gone`).
    pub gone: bool,
}

/// How a host built by the generic backend keeps a persisted var (`host.json`'s
/// `guest.persist`): two host members, each by its prelude target, called with the
/// var's key, its unit's and its own name (`Counter.best`). A var is loaded when
/// the instance makes its unit's frame, and saved after each run that ends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestPersist {
    /// `(key: string) -> T?`: the value kept under the key, or none (the var then
    /// starts at its starting value). `Store.get`.
    pub load: String,
    /// `(key: string, value: T)`: keep the value under the key. `Store.set`.
    pub save: String,
}

/// A bridged resource a mod's system may read (`resources.frame_clock`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resource {
    /// `manifold:frame_clock`.
    pub key: String,
    /// Its type id, as a system's `read_set` names it.
    pub type_id: u64,
    /// Its payload schema's name (`frame-clock`).
    pub payload: String,
    /// `client`, `server` or `both`.
    pub sides: String,
}

/// The host's tables for brain hooks [H2, H4]: where a brain file may name script
/// code and the shape each place expects, and the codes a task's failure and its
/// stop are numbered by. The compiler keeps no list of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrainHooks {
    /// The fail codes' names, in code order (`full` is 12).
    pub fail_codes: Vec<String>,
    /// Why a task stops (`ExitCode`), in code order.
    pub exit_codes: Vec<String>,
    /// Each place a `Script(…)` may stand: its path in the brain's schema
    /// (`Task.MoveTo.target`, `Cond.All`) and the shape it expects (`score`,
    /// `condition`, `target`, `task`, `event`).
    pub slots: Vec<(Vec<String>, String)>,
}

/// One name a part of `guest` gives (`guest.tasks` names `resume`).
fn guest_name(section: &Json, of: &str, name: &str) -> Result<String, String> {
    section
        .get(name)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("host.json: `guest.{of}` names no `{name}`"))
}

/// `guest.tasks`.
fn guest_tasks(t: &Json) -> Result<GuestTasks, String> {
    let rate = t
        .get("rate")
        .and_then(Json::as_u64)
        .and_then(|r| u32::try_from(r).ok())
        .filter(|r| *r > 0)
        .ok_or("host.json: `guest.tasks.rate` must be how many of the host's ticks make a second, a whole number above 0")?;
    Ok(GuestTasks {
        resume: guest_name(t, "tasks", "resume")?,
        wake: guest_name(t, "tasks", "wake")?,
        rate,
        cancel: t.get("cancel").and_then(Json::as_str).map(str::to_string),
        signals: t
            .get("signals")
            .map(|s| -> Result<GuestSignals, String> {
                Ok(GuestSignals {
                    send: guest_name(s, "tasks.signals", "send")?,
                    listen: guest_name(s, "tasks.signals", "listen")?,
                    deliver: guest_name(s, "tasks.signals", "deliver")?,
                })
            })
            .transpose()?,
    })
}

/// `guest.find`: each member a name, or left out.
fn guest_find(v: &Json) -> GuestFind {
    let member = |name: &str| v.get(name).and_then(|x| x.as_str()).map(str::to_string);
    GuestFind {
        all: member("all"),
        near: member("near"),
    }
}

/// `guest.mods`: each member a name, `call` and `serve` together, `things` with them.
fn guest_mods(v: &Json) -> Result<GuestMods, String> {
    let member = |name: &str| v.get(name).and_then(|x| x.as_str()).map(str::to_string);
    let mods = GuestMods {
        call: member("call"),
        serve: member("serve"),
        loaded: member("loaded"),
        things: member("things"),
        near: member("near"),
        raise: member("raise"),
        hear: member("hear"),
    };
    if mods.raise.is_some() != mods.hear.is_some() {
        return Err("host.json: `guest.mods` names `raise` and `hear` together: an event one mod raises comes out of one and into the others"
            .into());
    }
    if mods.call.is_some() != mods.serve.is_some() {
        return Err("host.json: `guest.mods` names `call` and `serve` together: a call into another mod comes out of one and into the other"
            .into());
    }
    if mods.things.is_some() && mods.call.is_none() {
        return Err("host.json: `guest.mods.things` needs `call` and `serve`: a thing found is called through the host"
            .into());
    }
    Ok(mods)
}

/// `guest.snapshot`.
fn guest_snapshot(s: &Json) -> Result<GuestSnapshot, String> {
    Ok(GuestSnapshot {
        save: guest_name(s, "snapshot", "save")?,
        load: guest_name(s, "snapshot", "load")?,
    })
}

/// Names of a code table (`[{ "code": 0, "name": "…" }, …]`), in code order.
fn code_names(j: &Json) -> Vec<String> {
    let mut rows: Vec<(u64, String)> = j
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| Some((r["code"].as_u64()?, r["name"].as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    rows.sort();
    rows.into_iter().map(|(_, n)| n).collect()
}

impl HostDescription {
    pub fn parse(text: &str) -> Result<Self, String> {
        let j: Json = serde_json::from_str(text).map_err(|e| format!("host.json: {e}"))?;
        let mut out = HostDescription {
            contract_version: j["contract_version"].as_str().unwrap_or("").to_string(),
            contract_hash: j["contract_hash"].as_str().unwrap_or("").to_string(),
            ..Default::default()
        };
        if let Some(resources) = j["resources"].as_object() {
            for (name, r) in resources {
                out.resources.insert(
                    name.clone(),
                    Resource {
                        key: r["key"].as_str().unwrap_or("").to_string(),
                        type_id: r["type_id"].as_u64().unwrap_or(0),
                        payload: r["payload"].as_str().unwrap_or("").to_string(),
                        sides: r["sides"].as_str().unwrap_or("").to_string(),
                    },
                );
            }
        }
        let types = j["types"]
            .as_object()
            .ok_or("host.json: `types`, the host's built-in types")?;
        for (name, kind) in types {
            let mut k = HostType::default();
            if let Some(members) = kind["members"].as_object() {
                for (mname, m) in members {
                    k.members.insert(
                        mname.clone(),
                        Member {
                            function: m["function"]
                                .as_str()
                                .or_else(|| m["op"].as_str())
                                .unwrap_or("")
                                .to_string(),
                            record: m["record"].as_str().unwrap_or("").to_string(),
                            effect: Effect::parse(m["effect"].as_str().unwrap_or("")),
                            sides: m["sides"].as_str().unwrap_or("").to_string(),
                            rollback: m["rollback"].as_str().unwrap_or("").to_string(),
                            refuses: m["refuses"].as_bool().unwrap_or(false),
                            call_modes: m["call_modes"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x.as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default(),
                        },
                    );
                }
            }
            if let Some(events) = kind["events"].as_object() {
                for (ename, e) in events {
                    k.events.insert(
                        ename.clone(),
                        Event {
                            bit: e["bit"].as_u64().unwrap_or(0) as u32,
                            channel: e["channel"].as_str().unwrap_or("").to_string(),
                            payload: e["payload"].as_str().unwrap_or("").to_string(),
                            schema: e["schema"].as_str().unwrap_or("").to_string(),
                        },
                    );
                }
            }
            out.types.insert(name.clone(), k);
        }
        out.surface = SurfaceProfile::from_json(&j["surface"])?;
        if let Some(assets) = j["assets"].as_object() {
            for (kind, registry) in assets {
                if let Some(r) = registry.as_str() {
                    out.assets.insert(kind.clone(), r.to_string());
                }
            }
        }
        if let Some(table) = j["assets_rollback"].as_object() {
            out.rollback_assets = Some(
                table
                    .iter()
                    .map(|(kind, on)| (kind.clone(), on.as_bool().unwrap_or(false)))
                    .collect(),
            );
        }
        let hooks = &j["exports"]["brain_hooks"];
        if hooks["fail_codes"].is_array() || hooks["slots"].is_array() {
            let slots = hooks["slots"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .flat_map(|row| {
                            let shape = row["shape"].as_str().unwrap_or("").to_string();
                            row["at"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|at| at.as_str())
                                .map(move |at| {
                                    (at.split('.').map(str::to_string).collect(), shape.clone())
                                })
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.brain_hooks = Some(BrainHooks {
                fail_codes: code_names(&hooks["fail_codes"]),
                exit_codes: code_names(&hooks["exit_codes"]),
                slots,
            });
        }
        if let Some(guest) = j["guest"].as_object() {
            let field = |name: &str| {
                guest
                    .get(name)
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .ok_or_else(|| format!("host.json: `guest` names no `{name}`"))
            };
            let persist = match guest.get("persist") {
                None => None,
                Some(p) => {
                    let part = |name: &str| {
                        p.get(name)
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                            .ok_or_else(|| format!("host.json: `guest.persist` names no `{name}`"))
                    };
                    Some(GuestPersist {
                        load: part("load")?,
                        save: part("save")?,
                    })
                }
            };
            let instances = match guest.get("instances") {
                None => None,
                Some(p) => {
                    let part = |name: &str| {
                        p.get(name)
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                            .ok_or_else(|| {
                                format!("host.json: `guest.instances` names no `{name}`")
                            })
                    };
                    if p.get("all").is_some() {
                        return Err("host.json: `guest.instances` names no `all`: every carrier of a unit is `guest.find.all`'s".into());
                    }
                    Some(GuestInstances {
                        load: part("load")?,
                        save: part("save")?,
                        gone: p.get("gone").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                }
            };
            out.guest = Some(Guest {
                world: field("world")?,
                entry: field("entry")?,
                print: guest
                    .get("print")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                persist,
                instances,
                tasks: guest.get("tasks").map(guest_tasks).transpose()?,
                snapshot: guest.get("snapshot").map(guest_snapshot).transpose()?,
                fire: guest
                    .get("fire")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                mods: guest.get("mods").map(guest_mods).transpose()?,
                random: guest
                    .get("random")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                fault: guest
                    .get("fault")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                find: guest.get("find").map(guest_find),
                transactions: guest
                    .get("transactions")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                ledger: guest
                    .get("ledger")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            });
        }
        if let Some(features) = j["features"].as_object() {
            for (name, on) in features {
                out.features
                    .insert(name.clone(), on.as_bool().unwrap_or(false));
            }
        }
        Ok(out)
    }

    /// Whether predicted code can resolve an asset of `kind` outside `server { }`:
    /// both machines know the kind's registry. A kind the table does not name, and
    /// every kind when there is no table, is the server's alone.
    pub fn rollback_asset(&self, kind: &str) -> bool {
        self.rollback_assets
            .as_ref()
            .and_then(|t| t.get(kind))
            .copied()
            .unwrap_or(false)
    }

    /// What a predicted handler may do with host function `function`
    /// (`manifold:entity/entity#players-in`, no version) outside `server { }`:
    /// `route`, `read` or `server`, as the description says of the member that is
    /// that function. `None` when no member is.
    pub fn rollback_of(&self, function: &str) -> Option<&str> {
        self.types
            .values()
            .flat_map(|k| k.members.values())
            .find(|m| m.function == function)
            .map(|m| m.rollback.as_str())
    }

    pub fn member(&self, kind: &str, name: &str) -> Result<&Member, String> {
        self.types
            .get(kind)
            .and_then(|k| k.members.get(name))
            .ok_or_else(|| format!("the host describes no `{kind}.{name}`"))
    }

    pub fn event(&self, kind: &str, name: &str) -> Result<&Event, String> {
        self.types
            .get(kind)
            .and_then(|k| k.events.get(name))
            .ok_or_else(|| format!("the host describes no event `{kind}.{name}`"))
    }
}

#[cfg(test)]
#[path = "../tests/src/description_rollback_assets_test.rs"]
mod rollback_assets_tests;
