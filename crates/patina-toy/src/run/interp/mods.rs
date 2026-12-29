//! Several mods on the interpreter, each its own world, sharing one toy host; or one
//! mod on many carriers, a world for each ([`InterpMods::on_carriers`]), as a host
//! that keeps a copy of each unit for each handle runs it.
//!
//! Each mod is checked by the database against the interfaces of the mods it uses
//! ([`crate::mods::analyse_all`]) and lowered here; the call ABI's code is the
//! generic backend's ([`CallAbi`]), its three low-level calls answered by this tier
//! as the toy host answers the built modules': a call is routed by the
//! [`Router`] to the world that serves it, whose served function runs as a run of
//! its own. When it returned, what it raised is heard and its persisted vars are
//! saved; when it failed, or trapped, the world is put back as it was before the
//! call (its memory, its log and the tasks it started). Either way the call is part
//! of the caller's transaction: when that is undone, so is the call
//! ([`super::transaction`]).
//!
//! An event goes through the toy's [`Outbox`](crate::run::outbox::Outbox) as the built modules'
//! `mods.raise` does: after the outermost run ends, each handler that hears it, its own
//! mod's first, runs in a run of its own ([`Crossing`] names the events by the names each world's
//! code knows them under).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use patina_backend::BodyRef;
use patina_db::Analysis;
use patina_interp::front::{Compiled, Typed};
use patina_interp::world::alloc;
use patina_interp::{Memory, Trap, Val};
use patina_link::generic::calls::{self, CallAbi, CallTable, OwnOffers, Routed, Router};
use patina_link::generic::{HeardOf, UnitNames};
use patina_sema::Ty;

use super::super::outbox::Sent;
use super::{Host, Interp, Profile, Refused, Stop, Tier};

mod release;

pub use release::Release;

/// One mod of several, lowered for this tier: its code, the call table its code
/// makes, and the events that cross between it and other mods.
pub struct ModCode {
    /// The mod's id: what a body is named by (`door::Door.start`).
    pub id: String,
    /// Its code, lowered.
    pub compiled: Compiled,
    /// The call table its build makes.
    pub table: CallTable,
    /// The events it tells other mods and hears from them.
    pub crossing: Crossing,
    /// Each unit its code names, by its identity (`bells::Bell`): how the host it
    /// runs on is asked about one, as the generic link names it.
    pub names: UnitNames,
}

/// The events one mod tells the host and the handlers the host runs of them and of
/// other mods', by the names its code waits for them under
/// ([`patina_sema::raise_name`]).
#[derive(Clone, Debug, Default)]
pub struct Crossing {
    /// Each event it tells, one of its own units' or one the host fired at it, by its
    /// name: its id, and whether other mods may hear it.
    pub raised: BTreeMap<String, (u64, bool)>,
    /// Each handler of an event, its own mod's, the host's or another mod's, by the id
    /// the host runs it by ([`calls::handler_id`]).
    pub handlers: BTreeMap<u64, Handler>,
    /// Each of its own events a unit raises as a trait's that other mods may hear
    /// through the trait, by its name: the unit's offer, and the ids it is told
    /// under ([`calls::trait_event_id`]).
    pub as_traits: BTreeMap<String, (u64, Vec<u64>)>,
    /// The keys of another mod's events its code waits for
    /// ([`patina_interp::world::Stub::mod_waits`]).
    pub waits: BTreeSet<i64>,
}

/// A handler of one event: its body, its unit, the event's values, and how many of
/// them it takes. A handler of a trait's event (`on Weighs.tipped(w, by: int)`) that
/// hears one of the mod's own units raise it is given the raising thing first: `thing`
/// is that unit's offer ([`calls::offer_id`]).
#[derive(Clone, Debug)]
pub struct Handler {
    pub(super) body: String,
    pub(super) unit: usize,
    pub(super) values: Vec<Ty>,
    pub(super) takes: usize,
    pub(super) thing: Option<u64>,
}

/// What a delivery that isn't an event's is called when it faults.
pub(super) const ANSWER: &str = "a waiting call's answer";

/// One mod of several, lowered for this tier.
pub fn compile_mod(analysis: &Analysis) -> Result<ModCode, Refused> {
    compile_mod_for(analysis, false)
}

/// [`compile_mod`], for a host that keeps a copy of each unit for each handle
/// (`instances`) and routes calls, carries answers and events between runs as the
/// toy does: a call onto another carrier's unit then goes through the host
/// ([`InterpMods::on_carriers`]).
pub fn compile_mod_for(analysis: &Analysis, instances: bool) -> Result<ModCode, Refused> {
    let own = analysis
        .units
        .iter()
        .take_while(|u| u.foreign.is_none())
        .count();
    let typed = Typed {
        src: analysis
            .files
            .first()
            .map(|(_, t, _)| t.clone())
            .unwrap_or_default(),
        diagnostics: Vec::new(),
        units: analysis.units.clone(),
        prelude: analysis.prelude.clone(),
        conserved: analysis.conserved.clone(),
        bodies: analysis
            .bodies
            .iter()
            .map(|(ci, which, body, _)| {
                let waits = matches!(which, BodyRef::Fn(fi) if analysis.units[*ci].fns[*fi].waits);
                (*ci, body.clone(), waits)
            })
            .collect(),
    };
    let checked = typed.lower();
    let Some(mut c) = checked.compiled else {
        return Err(Refused::Mistakes(checked.diagnostics));
    };
    // The file at the path the mod's build gives it, so a fault names it the same.
    if let (Some(f), Some((path, ..))) = (c.module.files.first_mut(), analysis.files.first()) {
        f.path.clone_from(path);
    }
    patina_link::generic::trait_fns(&mut c.module, &c.prelude).map_err(Refused::Broken)?;
    let structs = !c
        .prelude
        .limits
        .lacks(patina_sema::limits::Lack::StructDefaults);
    let (units, foreign) = c.units.split_at(own);
    let abi = CallAbi {
        mod_id: &analysis.mod_id,
        prelude: &c.prelude,
        units,
        foreign,
        own: OwnOffers::Remote,
        by_handle: instances,
        // The host carries answers between runs (`guest.tasks.signals`).
        answers: true,
        carriers: instances,
        // What offers a trait near a place, where the host lists them.
        near: !c
            .prelude
            .limits
            .lacks(patina_sema::limits::Lack::TraitsNear),
        // A struct's value reaches another mod, where the host carries it
        // (`guest.mods.call-struct`).
        structs,
    };
    let mut table = abi.table(&c.module);
    let (events, crossed) = events(&analysis.mod_id, &c, units, foreign);
    (table.raises, table.hears_own, table.hears) = (events.raises, events.hears_own, events.hears);
    // A trait value crosses keyed by its struct's mod, where the host carries a
    // struct's value to another mod, as the generic link keys it.
    let keyed = structs.then(|| patina_link::generic::longest_key(&c.prelude).unwrap_or(0));
    patina_link::wire::with_keyed_traits(keyed, || {
        let fs = abi.functions(&mut c.module, false)?;
        c.module.functions.extend(fs);
        // What the call ABI's code asks of a call through a trait value: its
        // structs' decoders, and the key a value crosses with.
        patina_link::generic::trait_fns(&mut c.module, &c.prelude)?;
        let waiting = calls::waiting_fns(&c.module, &analysis.mod_id, units, true, instances);
        c.module.functions.extend(waiting);
        let decoders = patina_link::generic::event_decoders(&c.module, units, foreign, &c.prelude);
        c.module.functions.extend(decoders);
        Ok::<(), String>(())
    })
    .map_err(Refused::Broken)?;
    let mut crossing = crossed;
    crossing.waits = mod_waits(&c.module, foreign);
    let names = UnitNames::of(&analysis.mod_id, units, foreign);
    c.units.truncate(own);
    c.layouts.truncate(own);
    super::add_persist_codecs(&mut c);
    Ok(ModCode {
        id: analysis.mod_id.clone(),
        compiled: c,
        table,
        crossing,
        names,
    })
}

/// The event lines of the call table of mod `mod_id` (its code `c`, its own `units`
/// and its dependencies' `foreign`), as the generic link makes them, and the same by
/// the names the code knows them under.
pub(super) fn events(
    mod_id: &str,
    c: &Compiled,
    units: &[patina_sema::UnitSig],
    foreign: &[patina_sema::UnitSig],
) -> (CallTable, Crossing) {
    // The toy carries events (`guest.mods.raise`), and answers.
    let between = patina_link::generic::EventsBetween {
        mod_id,
        foreign,
        carried: true,
        signals: true,
        // This tier's things are narrow (`CallAbi::functions`).
        wide: false,
    };
    let prelude = &c.prelude;
    let lines = patina_link::generic::event_table_lines(prelude, units, &between);
    let mut out = Crossing::default();
    let prefix = format!("{mod_id}::");
    for r in &lines.raises {
        let unit_event = r.name.strip_prefix(&prefix).unwrap_or(&r.name);
        if let Some((unit, event)) = unit_event.rsplit_once('.') {
            let name = patina_sema::raise_name(prelude, unit, event);
            if r.of_trait {
                let offer = calls::offer_id(prelude, mod_id, unit);
                let told = out.as_traits.entry(name).or_insert((offer, Vec::new()));
                told.1.push(r.event);
            } else {
                out.raised.insert(name, (r.event, true));
            }
        }
    }
    let of_unit = |u: Option<&patina_sema::UnitSig>, event: &str| -> Vec<Ty> {
        let e = u.and_then(|u| u.events.iter().find(|e| e.name == event));
        e.map(|e| e.params.iter().map(|(_, t)| *t).collect())
            .unwrap_or_default()
    };
    for h in patina_link::generic::hearings(prelude, units, &between) {
        let body = &units[h.unit].handlers[h.handler].qualified;
        let Some(b) = c.bodies.iter().find(|b| b.qualified == *body) else {
            continue;
        };
        let mut offer = None;
        let values = match &h.of {
            HeardOf::Own { unit, event } => {
                let name = patina_sema::raise_name(prelude, unit, event);
                let id = calls::event_id(mod_id, unit, event);
                out.raised.entry(name).or_insert((id, false));
                offer = h.thing.then(|| calls::offer_id(prelude, mod_id, unit));
                of_unit(units.iter().find(|u| u.name == *unit), event)
            }
            HeardOf::Fired(event) => {
                let name = patina_sema::host_event_name(event);
                out.raised
                    .insert(name, (calls::fired_event_id(event), false));
                let e = prelude.event(event);
                e.map(|e| e.params.iter().map(|p| p.ty).collect())
                    .unwrap_or_default()
            }
            HeardOf::Dependency { unit, event, .. } => {
                of_unit(foreign.iter().find(|u| u.name == *unit), event)
            }
            HeardOf::Trait { of, event } => {
                let events = &prelude.traits[*of as usize].events;
                let e = events.iter().find(|e| e.name == *event);
                let given = e.into_iter().flat_map(|e| e.params.iter().map(|(_, t)| *t));
                std::iter::once(Ty::Thing(*of)).chain(given).collect()
            }
        };
        let takes = b.lowered.function.params.len() - patina_ir::lower::HANDLER_PREFIX.len();
        let handler = Handler {
            body: body.clone(),
            unit: h.unit,
            values,
            takes: match h.thing {
                true => takes.saturating_sub(THING_VALUES),
                false => takes,
            },
            thing: offer.filter(|_| takes > 0),
        };
        out.handlers.insert(h.id, handler);
    }
    let table = CallTable {
        raises: lines.raises,
        hears_own: lines.own,
        hears: lines.hears,
        ..CallTable::default()
    };
    (table, out)
}

/// How many values a thing is on this tier: its handle, its lasting id and its
/// offer (narrow, as `CallAbi::functions` is given it).
const THING_VALUES: usize = 3;

/// The keys of the dependencies' (`foreign`) events the code of `m` waits for: the
/// hash of each one's name ([`patina_sema::mod_event_name`]) its waits read it by.
fn mod_waits(m: &patina_ir::Module, foreign: &[patina_sema::UnitSig]) -> BTreeSet<i64> {
    let waited = patina_link::scan::called_with_prefix(m, patina_ir::lower::task_rt::EVENT_TAKE);
    let mut out = BTreeSet::new();
    for c in foreign {
        let Some(module) = c.foreign.as_deref() else {
            continue;
        };
        for e in &c.events {
            let name = patina_sema::mod_event_name(module, &c.name, &e.name);
            if waited.contains(&name) {
                out.insert(patina_host::fnv1a(name.as_bytes(), patina_host::FNV_OFFSET) as i64);
            }
        }
    }
    out
}

/// Answers a call nothing else does: finding carriers, as the host the worlds stand
/// for lists them. A world's `patina.query.unit.<Unit>` reaches it named by the
/// unit's identity, `patina.query.unit.<mod>::<Unit>`, as the generic link names the
/// unit to its host ([`UnitNames`]).
pub type FindHook =
    Box<dyn Fn(&str, &[Val], &mut Memory, &mut u32) -> Option<Result<Vec<Val>, Trap>>>;

/// The worlds of mods running together, and the router between them.
struct Mods<'c> {
    /// Each mod's code, and itself: what a spare world of a mod is made from.
    codes: Vec<&'c ModCode>,
    me: Weak<Mods<'c>>,
    worlds: Vec<RefCell<Interp<'c>>>,
    /// Each world's mod (its index among `ids`) and the carrier its runs are
    /// about: none for a mod's one world on a host of singletons.
    places: Vec<(usize, Option<u64>)>,
    ids: Vec<String>,
    router: RefCell<Router>,
    host: Rc<RefCell<Host>>,
    find: FindHook,
    /// What an upgrade running on a released version reads of the older copy
    /// ([`release`]), by `<Unit>.<name>`.
    reads: RefCell<BTreeMap<String, release::Old>>,
    /// Each carrier's handle, with the identities of the units it carries
    /// (`bells::Bell`), of every mod: none on a host of singletons.
    carries: Rc<BTreeMap<u64, BTreeSet<String>>>,
    /// The worlds whose copies the host keeps, on carriers: each a run about its
    /// carrier kept, as a built module's run saves its copies at its end. A copy
    /// never kept is no older release's, so a release doesn't upgrade it.
    kept: RefCell<BTreeSet<usize>>,
    /// The worlds a run in progress served calls in that returned: kept with it.
    touched: RefCell<BTreeSet<usize>>,
}

/// Mods running together on the interpreter: a [`Tier`] whose bodies are named by
/// their mod (`door::Door.start`).
pub struct InterpMods<'c> {
    mods: Rc<Mods<'c>>,
}

/// A refusal that traps the run: a fault, as a wasm trap is.
fn fault(why: String) -> Trap {
    Trap::Wasm(why)
}

/// The string at `p`, `n` bytes long.
fn text(mem: &Memory, p: Val, n: Val) -> Result<String, Trap> {
    Ok(String::from_utf8_lossy(mem.read(p.i32() as u32, n.i32() as u32)?).into_owned())
}

impl<'c> InterpMods<'c> {
    /// `compiled` (each lowered by [`compile_mod`]) in worlds of their own sharing
    /// one host whose store is `store`, their calls routed by `router`, where each
    /// is registered in this order.
    pub fn new(
        compiled: &'c [ModCode],
        router: Router,
        store: crate::run::store::Store,
    ) -> InterpMods<'c> {
        let host = Rc::new(RefCell::new(Host {
            store,
            several: compiled.len() > 1,
            ..Host::default()
        }));
        let mods = Rc::new_cyclic(|me: &Weak<Mods<'c>>| {
            let worlds = compiled
                .iter()
                .enumerate()
                .map(|(i, code)| {
                    let mut w =
                        Interp::on(&code.compiled, host.clone(), i, &code.id, &Profile::toy());
                    w.cross(&code.crossing);
                    answer_through(&mut w, me, &code.names);
                    w.load_saved();
                    RefCell::new(w)
                })
                .collect();
            Mods {
                codes: compiled.iter().collect(),
                me: me.clone(),
                worlds,
                places: (0..compiled.len()).map(|i| (i, None)).collect(),
                ids: compiled.iter().map(|code| code.id.clone()).collect(),
                router: RefCell::new(router),
                host: host.clone(),
                find: Box::new(super::find),
                reads: RefCell::default(),
                kept: RefCell::default(),
                touched: RefCell::default(),
                carries: Rc::default(),
            }
        });
        InterpMods { mods }
    }

    /// Mods `codes` on carriers, one world for each mod on each of `nodes` (its
    /// handle, which is also its lasting id, and the units it carries, each a mod's
    /// index among `codes` and the unit's among that mod's), mod by mod, each mod's
    /// in the nodes' order, sharing one host whose members `profile` says and whose
    /// carriers `find` lists. `router` routes their calls, each mod registered in
    /// `codes`' order on a router of instances ([`Router::by_handle`]). A call onto
    /// another carrier's unit goes through the host to that carrier's world
    /// ([`patina_link::generic::calls`]'s carriers), and a call back into a world
    /// whose run is in progress is refused, as a host of instances refuses it.
    pub fn on_carriers(
        codes: &[&'c ModCode],
        router: Router,
        nodes: &[(u64, BTreeSet<(usize, usize)>)],
        profile: &Profile,
        find: FindHook,
    ) -> Result<InterpMods<'c>, String> {
        let host = Rc::new(RefCell::new(Host {
            several: codes.len() > 1,
            ..Host::default()
        }));
        let places: Vec<(usize, Option<u64>)> = (0..codes.len())
            .flat_map(|m| nodes.iter().map(move |(h, _)| (m, Some(*h))))
            .collect();
        let carries: Rc<BTreeMap<u64, BTreeSet<String>>> = Rc::new(carried_names(codes, nodes));
        let mods = Rc::new_cyclic(|me: &Weak<Mods<'c>>| {
            let worlds = (places.iter().enumerate())
                .map(|(i, (m, handle))| {
                    let code = codes[*m];
                    let handle = handle.unwrap_or_default();
                    let mine: BTreeSet<usize> = (nodes.iter())
                        .filter(|(h, _)| *h == handle)
                        .flat_map(|(_, cs)| cs.iter().filter(|(of, _)| of == m).map(|(_, ci)| *ci))
                        .collect();
                    RefCell::new(carrier_world(
                        code,
                        (i, handle, mine),
                        &host,
                        profile,
                        me,
                        &carries,
                    ))
                })
                .collect();
            Mods {
                codes: codes.to_vec(),
                me: me.clone(),
                worlds,
                places,
                ids: codes.iter().map(|code| code.id.clone()).collect(),
                router: RefCell::new(router),
                host: host.clone(),
                find,
                reads: RefCell::default(),
                kept: RefCell::default(),
                touched: RefCell::default(),
                carries,
            }
        });
        Ok(InterpMods { mods })
    }

    /// Each world told the host sends a carrier's gone notice
    /// (`guest.instances.gone`): a wait on another carrier's event also waits for
    /// it ([`patina_interp::world::Stub::gone`]).
    pub fn send_gone_notices(&mut self) {
        for w in &self.mods.worlds {
            w.borrow_mut().world.m.host.gone = true;
        }
    }

    /// Carrier `handle` gone: its world runs nothing again, and its gone notice
    /// ([`patina_ir::carrier_gone_key`], no values) goes to each world whose paused
    /// calls wait for it, a run of its own each, as the built tiers hand it on.
    pub fn gone(&mut self, handle: u64) -> Result<(), Stop> {
        let key = patina_ir::carrier_gone_key(handle as i64);
        self.mods.host.borrow_mut().outbox.send(Sent::Answer {
            key: key as u64,
            payload: Vec::new(),
        });
        self.in_run_after(Ok(()))
    }

    /// The world of mod `m` (its index among the mods) on the carrier with handle
    /// `handle`, on carriers.
    pub fn world_on(&self, m: usize, handle: u64) -> Option<usize> {
        self.mods
            .places
            .iter()
            .position(|place| *place == (m, Some(handle)))
    }

    /// The index of the mod `id` among the mods running together.
    pub fn mod_index(&self, id: &str) -> Option<usize> {
        self.mods.ids.iter().position(|m| m == id)
    }

    /// How many mods run together.
    pub fn mods(&self) -> usize {
        self.mods.ids.len()
    }

    /// Run the body named `entry` in world `w`, as [`Tier::run`] runs one.
    pub fn run_in(&mut self, w: usize, entry: &str) -> Result<i64, Stop> {
        self.in_run(w, |me| me.run_one(entry))
    }

    /// Resume world `w`'s paused calls due at `now`, as [`Tier::resume`] does.
    pub fn resume_in(&mut self, w: usize, now: i64) -> Result<(), Stop> {
        self.in_run(w, |me| me.resume_one(now))
    }

    /// The tick world `w`'s paused calls are next due, as [`Tier::wake`] says.
    pub fn wake_in(&self, w: usize) -> i64 {
        self.mods.worlds[w].borrow().wake()
    }

    /// World `m`'s `f`, as a run of its mod's, then what the runs sent handed on, in
    /// order, each delivery a run of its own.
    fn in_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Interp<'c>) -> Result<T, Stop>,
    ) -> Result<T, Stop> {
        let v = self.one_run(m, f);
        self.in_run_after(v)
    }

    /// What the runs sent handed on, in order, each delivery a run of its own, after
    /// a run that gave `v`.
    fn in_run_after<T>(&mut self, v: Result<T, Stop>) -> Result<T, Stop> {
        let v = v?;
        loop {
            let next = self.mods.host.borrow_mut().outbox.take_next();
            match next {
                None => return Ok(v),
                Some(Sent::Raised {
                    from,
                    event,
                    handle,
                    payload,
                }) => {
                    let from = self.mods.places[from].0;
                    let hearers = self.mods.router.borrow().hearers(from, event);
                    for h in hearers {
                        for w in self.mods.worlds_of(h.module, handle) {
                            self.deliver(w, &h.by, |me| me.hear(h.handler, &payload))?;
                        }
                    }
                }
                // To the world whose paused call waits for it, as `tasks.listen`
                // tells the built tiers.
                Some(Sent::Answer { key, payload }) => {
                    for to in 0..self.mods.worlds.len() {
                        let waits = self.mods.worlds[to]
                            .borrow()
                            .world
                            .waits_for_answer(key as i64);
                        if waits {
                            self.deliver(to, ANSWER, |w| {
                                w.world.deliver_answer(key as i64, &payload);
                                Ok(())
                            })?;
                        }
                    }
                }
            }
        }
    }

    /// World `w`'s `f`, the run of `by` something is handed on to. One that faults
    /// undoes itself alone, the world as it was before, and is kept beside the others.
    fn deliver(
        &mut self,
        w: usize,
        by: &str,
        f: impl FnOnce(&mut Interp<'c>) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        let before = self.mods.worlds[w].borrow().save();
        let r = self.one_run(w, f);
        if r != Err(Stop::Fault) {
            return r;
        }
        self.mods.worlds[w].borrow_mut().put_back(before);
        let h = &mut *self.mods.host.borrow_mut();
        let why = h.fault.take();
        h.outbox.faulted(by, why);
        Ok(())
    }

    /// World `m`'s `f`, as a run of its mod's: the router told it runs. What a run
    /// that faults sent is dropped.
    fn one_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Interp<'c>) -> Result<T, Stop>,
    ) -> Result<T, Stop> {
        let mut router = self.mods.router.borrow_mut();
        router.clear();
        let (of, on) = self.mods.places[m];
        router.enter(of, on.unwrap_or(0)).map_err(Stop::Broken)?;
        drop(router);
        let r = self.mods.worlds[m].borrow_mut().marked(f);
        self.mods.put_back();
        self.mods.router.borrow_mut().clear();
        let touched = std::mem::take(&mut *self.mods.touched.borrow_mut());
        if r.is_ok() {
            let mut kept = self.mods.kept.borrow_mut();
            kept.insert(m);
            kept.extend(touched);
        }
        r
    }
}

/// Each node's handle, with the identities of the units it carries, of every mod
/// (`bells::Bell`): what a world's carrier check (`Node with bells.Bell`) reads,
/// whichever mod's code asks, by the unit's identity.
fn carried_names(
    codes: &[&ModCode],
    nodes: &[(u64, BTreeSet<(usize, usize)>)],
) -> BTreeMap<u64, BTreeSet<String>> {
    (nodes.iter())
        .map(|(h, cs)| {
            let names = cs
                .iter()
                .map(|(m, ci)| codes[*m].names.own(&codes[*m].compiled.units[*ci]))
                .collect();
            (*h, names)
        })
        .collect()
}

/// The world of mod `code` on a carrier: its index among the worlds, the carrier's
/// handle and the units of the mod it carries (`place`), its members answered from
/// `host` as `profile` says, its calls through the mods' runner `me`, and the
/// carriers' units `carries` what its carrier checks read.
fn carrier_world<'c>(
    code: &'c ModCode,
    (i, handle, mine): (usize, u64, BTreeSet<usize>),
    host: &Rc<RefCell<Host>>,
    profile: &Profile,
    me: &Weak<Mods<'c>>,
    carries: &Rc<BTreeMap<u64, BTreeSet<String>>>,
) -> Interp<'c> {
    let mut w = Interp::on(&code.compiled, host.clone(), i, &code.id, profile);
    w.cross(&code.crossing);
    w.carried = Some(mine);
    answer_through(&mut w, me, &code.names);
    let stub = &mut w.world.m.host;
    stub.carrier = Some(handle as i64);
    let carries = carries.clone();
    let names = code.names.clone();
    stub.has = Box::new(move |unit, h| {
        let carried = carries.get(&(h as u64));
        (names.identity(unit)).is_some_and(|id| carried.is_some_and(|us| us.contains(id)))
    });
    // A generic host's handle is its lasting id.
    stub.again = Some(Box::new(Some));
    w
}

/// World `w`'s calls of what its backend's link would give it answered by the mods'
/// runner, `me`: a search for a unit's carriers named by the unit's identity in
/// `names`, as the link names it to the host.
fn answer_through<'c>(w: &mut Interp<'c>, me: &Weak<Mods<'c>>, names: &UnitNames) {
    let me = me.clone();
    let names = names.clone();
    w.world.m.host.calls = Some(Box::new(move |name, args, mem, heap| {
        let mods = me.upgrade()?;
        let query = patina_ir::query_unit_entry("");
        match name.strip_prefix(&query) {
            Some(held) => {
                let identity = names.identity(held)?;
                mods.answer(&patina_ir::query_unit_entry(identity), args, mem, heap)
            }
            None => mods.answer(name, args, mem, heap),
        }
    }));
}

impl Mods<'_> {
    /// The worlds of mod `m` a run about `handle` reaches: its one world on a host of
    /// singletons, else the world of that carrier.
    fn worlds_of(&self, m: usize, handle: u64) -> Vec<usize> {
        (self.places.iter().enumerate())
            .filter(|(_, (of, on))| *of == m && on.is_none_or(|h| h == handle))
            .map(|(w, _)| w)
            .collect()
    }

    /// Each world an undone transaction entered put back, in the order the
    /// transactions were undone (an outer one's older copy last).
    fn put_back(&self) {
        let undone = std::mem::take(&mut self.host.borrow_mut().undone);
        for (m, saved) in undone {
            self.worlds[m].borrow_mut().put_back(saved);
        }
    }

    /// A call the mod's code makes of what its own backend's link would give it:
    /// [`calls::CALL`], [`calls::THINGS`], [`patina_ir::MOD_LOADED`], and finding
    /// carriers ([`super::find`]).
    fn answer(
        &self,
        name: &str,
        args: &[Val],
        mem: &mut Memory,
        heap: &mut u32,
    ) -> Option<Result<Vec<Val>, Trap>> {
        if let Some(old) = self.old_field(name, mem, heap) {
            return Some(old);
        }
        Some(match name {
            calls::CALL => self.call(args, mem, heap),
            calls::CALL_STRUCT => self.call_struct(args, mem, heap),
            calls::CURRENT_TASK => Ok(vec![Val::I64(self.host.borrow().current)]),
            // An answer, sent after the run as `tasks.send` sends it.
            calls::SIGNAL => mem
                .read(args[1].i32() as u32, args[2].i32() as u32)
                .map(|bytes| {
                    let payload = bytes.to_vec();
                    let key = args[0].i64() as u64;
                    self.host
                        .borrow_mut()
                        .outbox
                        .send(Sent::Answer { key, payload });
                    vec![]
                }),
            calls::THINGS | calls::THINGS_NEAR => {
                // One entity here carries every mod's units, on the toy's one spot.
                let mut offers = self.router.borrow().offers(args[0].i64() as u64);
                if name == calls::THINGS_NEAR {
                    let place = [args[1].f64(), args[2].f64(), args[3].f64()];
                    if super::super::stage::near(place, args[4].f64()).is_empty() {
                        offers.clear();
                    }
                }
                let p = alloc(heap, mem, (offers.len() as u32 * 16).max(8), 8);
                let mut out = Ok(vec![Val::I32(p as i32), Val::I32(offers.len() as i32)]);
                for (k, (_, unit)) in offers.iter().enumerate() {
                    let at = p + 16 * k as u32;
                    if let Err(e) = mem
                        .write(at, &0u64.to_le_bytes())
                        .and_then(|()| mem.write(at + 8, &unit.to_le_bytes()))
                    {
                        out = Err(e);
                    }
                }
                out
            }
            patina_ir::MOD_LOADED => text(mem, args[0], args[1])
                .map(|m| vec![Val::I32(i32::from(self.router.borrow().loaded(&m)))]),
            _ => return (self.find)(name, args, mem, heap),
        })
    }

    /// A call the host refuses, which faults the run that made it: `why`, kept for the
    /// host to say, as the built tiers' hosts keep it.
    fn refuse(&self, why: String) -> Trap {
        self.host.borrow_mut().fault = Some(why.clone());
        fault(why)
    }

    /// [`calls::CALL`]: routed to the world that serves it, which serves it in a run
    /// of its own; its answer's bytes put in the caller's memory.
    fn call(&self, args: &[Val], mem: &mut Memory, heap: &mut u32) -> Result<Vec<Val>, Trap> {
        self.put_back();
        let (unit, function, handle) = (args[0].i64(), args[1].i64(), args[2].i64());
        let bytes = mem
            .read(args[3].i32() as u32, args[4].i32() as u32)?
            .to_vec();
        let routed = self
            .router
            .borrow()
            .route(unit as u64, function as u64, handle as u64)
            .map_err(|why| self.refuse(why))?;
        self.serve_routed(&routed, handle, &bytes, mem, heap)
    }

    /// [`calls::CALL_STRUCT`]: a call through a trait value whose struct is another
    /// mod's, routed by the struct's key to the mod that serves it, or to its trait's
    /// default for a value ([`patina_link::generic::calls::Router::route_struct`]),
    /// served about no carrier.
    fn call_struct(
        &self,
        args: &[Val],
        mem: &mut Memory,
        heap: &mut u32,
    ) -> Result<Vec<Val>, Trap> {
        self.put_back();
        let key = text(mem, args[0], args[1])?;
        let function = args[2].i64() as u64;
        let bytes = mem
            .read(args[3].i32() as u32, args[4].i32() as u32)?
            .to_vec();
        let routed = self
            .router
            .borrow()
            .route_struct(&key, function, &bytes)
            .map_err(|why| self.refuse(why))?;
        self.serve_routed(&routed, 0, &bytes, mem, heap)
    }

    /// A routed call served in a run of its own by the world of its mod on
    /// `handle`; its answer's bytes put in the caller's memory.
    fn serve_routed(
        &self,
        routed: &Routed,
        handle: i64,
        bytes: &[u8],
        mem: &mut Memory,
        heap: &mut u32,
    ) -> Result<Vec<Val>, Trap> {
        // A default of the caller's own: it runs it itself.
        if routed.not_served {
            let p = alloc(heap, mem, 1, 8);
            return Ok(vec![Val::I32(0), Val::I32(p as i32), Val::I32(0)]);
        }
        let bytes = routed.args(bytes);
        let (unit, function) = (routed.unit as i64, routed.function as i64);
        let of = routed.module;
        let target = self
            .worlds_of(of, handle as u64)
            .into_iter()
            .next()
            .ok_or_else(|| {
                fault(format!(
                    "a call onto handle {handle}, which `{}` isn't on",
                    self.ids[of]
                ))
            })?;
        let spare = self
            .router
            .borrow_mut()
            .enter_routed(routed, handle as u64)
            .map_err(|why| self.refuse(why))?;
        if spare > 0 {
            let answer = self.serve_aside(of, (unit, function, handle), &bytes);
            self.router.borrow_mut().leave();
            return give_answer(answer?, mem, heap);
        }
        let mut world = self.worlds[target].try_borrow_mut().map_err(|_| {
            self.refuse(format!("a call into `{}`, which is running", self.ids[of]))
        })?;
        // Part of the caller's transaction: the world kept as it was first.
        if self.host.borrow().entered.entering(target) {
            let saved = world.save();
            let h = &mut *self.host.borrow_mut();
            h.entered.enter(target, saved, &h.store);
        }
        let answer = world.serve(unit, function, handle, &bytes);
        drop(world);
        self.router.borrow_mut().leave();
        let (ok, out) = answer?;
        if ok {
            self.touched.borrow_mut().insert(target);
        }
        give_answer((ok, out), mem, heap)
    }

    /// A struct's function served by a spare world of mod `of`, which is running: a
    /// world of its own, of which nothing is kept.
    fn serve_aside(
        &self,
        of: usize,
        (unit, function, handle): (i64, i64, i64),
        bytes: &[u8],
    ) -> Result<(bool, Vec<u8>), Trap> {
        let code = self.codes[of];
        let mut world = Interp::on(
            &code.compiled,
            self.host.clone(),
            of,
            &code.id,
            &Profile::toy(),
        );
        world.cross(&code.crossing);
        answer_through(&mut world, &self.me, &code.names);
        let store = self.host.borrow().store.clone();
        let answer = world.serve(unit, function, handle, bytes);
        self.host.borrow_mut().store = store;
        answer
    }
}

impl Interp<'_> {
    /// Another mod's call of this one's function, `args` its arguments' bytes: a run
    /// of its own ([`calls::SERVE`]), kept when the function returned, and undone
    /// when it failed or trapped. Whether it returned, and its answer's bytes.
    fn serve(
        &mut self,
        unit: i64,
        function: i64,
        handle: i64,
        args: &[u8],
    ) -> Result<(bool, Vec<u8>), Trap> {
        let before = self.save();
        // A transaction inside the caller's: undone when the call fails.
        super::transaction::begin(&self.host);
        let p = self.world.m.host.alloc_bytes(&mut self.world.m.mem, args);
        self.world.m.fuel = 10_000_000;
        let ctx = self.world.m.host.ctx as i32;
        let r = self.world.m.call(
            calls::SERVE,
            &[
                Val::I32(ctx),
                Val::I64(unit),
                Val::I64(function),
                Val::I64(handle),
                Val::I32(p as i32),
                Val::I32(args.len() as i32),
            ],
        );
        let answer = r.and_then(|v| {
            let bytes = self
                .world
                .m
                .mem
                .read(v[1].i32() as u32, v[2].i32() as u32)?
                .to_vec();
            Ok((v[0].i32() == 1, bytes))
        });
        match answer {
            Ok((true, bytes)) => {
                self.settle();
                self.finish().map_err(|s| match s {
                    Stop::Fault => fault("the call ended holding a value it would lose".into()),
                    Stop::Broken(e) => Trap::Host(e),
                })?;
                Ok((true, bytes))
            }
            other => {
                super::transaction::end(&self.host, false);
                self.put_back(before);
                other
            }
        }
    }
}

impl Tier for InterpMods<'_> {
    fn set_now(&mut self, tick: i64) {
        for w in &self.mods.worlds {
            w.borrow_mut().set_now(tick);
        }
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        let (m, name) = crate::mods::split_entry(entry)
            .ok_or_else(|| Stop::Broken(format!("`{entry}` names no mod")))?;
        let i = (self.mods.ids.iter().position(|id| id == m))
            .and_then(|m| self.mods.places.iter().position(|(of, _)| *of == m))
            .ok_or_else(|| Stop::Broken(format!("no mod `{m}` is loaded")))?;
        let name = name.to_string();
        self.in_run(i, |w| w.run_one(&name))
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        for m in 0..self.mods.worlds.len() {
            let due = (0..=now).contains(&self.mods.worlds[m].borrow().wake());
            if due {
                self.in_run(m, |w| w.resume_one(now))?;
            }
        }
        Ok(())
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        for m in 0..self.mods.worlds.len() {
            self.in_run(m, |w| w.fire_one(event, payload))?;
        }
        Ok(())
    }

    fn wake(&self) -> i64 {
        (self.mods.worlds.iter())
            .map(|w| w.borrow().wake())
            .filter(|w| *w >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn swap(&mut self, _: &[patina_link::carry::CellMove]) -> Result<(), String> {
        Err("mods running together aren't swapped".into())
    }

    fn decline(&mut self) -> Result<(), String> {
        Err("mods running together aren't swapped".into())
    }

    fn release(&mut self) -> Result<(), String> {
        Err("mods running together aren't released".into())
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.mods.host.borrow_mut().lines)
    }

    fn take_fault(&mut self) -> Option<String> {
        self.mods.host.borrow_mut().fault.take()
    }

    fn take_faulted(&mut self) -> Vec<String> {
        self.mods.host.borrow_mut().outbox.take_faults()
    }

    fn store(&self) -> crate::run::store::Store {
        self.mods.host.borrow().store.clone()
    }

    fn ledger(&self) -> BTreeMap<String, i64> {
        self.mods.host.borrow().ledger.cells()
    }
}

/// A call's answer, whether it returned and its bytes, put in the caller's memory.
fn give_answer(
    (ok, out): (bool, Vec<u8>),
    mem: &mut Memory,
    heap: &mut u32,
) -> Result<Vec<Val>, Trap> {
    let p = alloc(heap, mem, (out.len() as u32).max(1), 8);
    mem.write(p, &out)?;
    Ok(vec![
        Val::I32(i32::from(ok)),
        Val::I32(p as i32),
        Val::I32(out.len() as i32),
    ])
}
