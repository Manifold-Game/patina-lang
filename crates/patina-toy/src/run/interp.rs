//! Tier 1: the PIR interpreter over the front end's output, with the toy host's
//! members answered in Rust.
//!
//! The script is checked and lowered by [`patina_interp::front::Front`] over the
//! toy prelude, with no backend, and run by [`patina_interp::world::World`]: one
//! copy of each actor, every var at its starting value. This tier answers what the
//! generic backend's glue would ask the host (`Console.print`, `Store.get`,
//! `Store.set`, `Clock.now`, `Task.cancel`) and does itself what the backend's link
//! adds: a `saved` var's load and save, hearing what a body raised and what the
//! host fires, waking the paused calls that wait for it, and resuming paused calls
//! (the world's tasks, resumed as the backend's pass resumes them). A `saved` var's
//! value crosses to the store as the link's codec writes it, whose functions this
//! tier adds to the module ([`add_persist_codecs`]): the store's bytes are the
//! format's, and the built tiers' must match them.
//! It shares no code with [`super::wasm`] past the front end, so where they
//! disagree one is wrong. It has no instance to save: a reload keeps its world,
//! and the other tiers show that their saved bytes carry the same run. A swap
//! makes a world of the next version and carries the running one's vars and paused
//! calls into it ([`swap`]), by the rule the built tiers' decoders follow.
//!
//! A stock is kept in the toy's ledger ([`super::ledger`]): this tier answers each
//! op on one (the world's [`patina_interp::world::Stub::ledger`]) by the cell names
//! the generic backend gives (`Bank.vault`, `Bank.boxes/7`), and makes each run a
//! transaction of it, and each nested run (a call that can fail) one inside it.
//! A call into another mod is part of the caller's transaction: the world it
//! enters is put back when the transaction is undone ([`transaction`]).

pub mod mods;
mod swap;
mod transaction;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use patina_interp::front::{Compiled, UpgradeReads};
use patina_interp::world::{Resumed, World};
use patina_interp::{Memory, Trap, Val};
use patina_sema::{Assets, Diagnostic, Ty, UnitSig};

use super::ledger::Ledger;
use super::store::{self, Store};
use super::{Stop, Tier};
use crate::ToyHost;

/// Why a script didn't compile for this tier.
#[derive(Debug)]
pub enum Refused {
    /// The front end's diagnostics: the script's mistakes.
    Mistakes(Vec<Diagnostic>),
    /// What the tier adds to the PIR couldn't be made.
    Broken(String),
}

/// Check and lower one script for this tier.
pub fn compile(src: &str) -> Result<Compiled, Refused> {
    compile_reading(src, UpgradeReads::default())
}

/// [`compile`], each unit's `upgrade(old)` reading the old fields `reads` gives it:
/// what a build against the mod's shape ledger found ([`ToyHost::front`] reads no
/// ledger).
pub fn compile_reading(src: &str, reads: UpgradeReads) -> Result<Compiled, Refused> {
    let checked = ToyHost
        .front()
        .with_upgrade_reads(reads)
        .check_with(src, &Assets::default());
    let Some(mut c) = checked.compiled else {
        return Err(Refused::Mistakes(checked.diagnostics));
    };
    // What a call through a trait value asks of a backend, what a wait for an
    // event reads its values with, and the end of a task that would answer another
    // mod's call (one mod alone: nothing to send), made as the generic backend
    // makes them.
    patina_link::generic::trait_fns(&mut c.module, &c.prelude).map_err(Refused::Broken)?;
    // A call through a thing of the script's own unit (`self` passed where a trait it
    // offers is wanted): the call ABI's trait entries, each own offer called as
    // `patina.remote.<q>`, which the one carrier answers directly.
    let abi = patina_link::generic::calls::CallAbi {
        mod_id: "",
        prelude: &c.prelude,
        units: &c.units,
        foreign: &[],
        own: patina_link::generic::calls::OwnOffers::Remote,
        by_handle: false,
        answers: false,
        carriers: false,
        near: !c
            .prelude
            .limits
            .lacks(patina_sema::limits::Lack::TraitsNear),
        // One mod: no struct of another's reaches it.
        structs: false,
    };
    let fs = abi
        .functions(&mut c.module, false)
        .map_err(Refused::Broken)?;
    c.module.functions.extend(fs);
    // What the call ABI's code asks of a call through a trait value: its structs'
    // decoders, and the key a value crosses with.
    patina_link::generic::trait_fns(&mut c.module, &c.prelude).map_err(Refused::Broken)?;
    let waiting = patina_link::generic::calls::waiting_fns(&c.module, "", &c.units, false, false);
    c.module.functions.extend(waiting);
    let decoders = patina_link::generic::event_decoders(&c.module, &c.units, &[], &c.prelude);
    c.module.functions.extend(decoders);
    add_persist_codecs(&mut c);
    Ok(c)
}

/// Each `saved` var's encoder and decoder ([`patina_link::generic::persist`]), and
/// the codecs' own functions the module doesn't have yet: what this tier writes a
/// var to the store with, and reads it back with.
pub fn add_persist_codecs(c: &mut Compiled) {
    use patina_link::generic::persist;
    let mut fs = persist::codec_fns(&c.units, &c.layouts, &c.prelude);
    if fs.is_empty() {
        return;
    }
    fs.extend(patina_link::state::runtime_fns());
    for f in fs {
        if !c.module.functions.iter().any(|g| g.name == f.name) {
            c.module.functions.push(f);
        }
    }
}

/// What one of a host's members does on this tier, which answers it in Rust as the
/// host answers the built modules' imports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Member {
    /// Writes its text as a line of the transcript (`console.print`, `log.line`).
    Line,
    /// Reads the store: a whole number kept under its text, if any.
    StoreGet,
    /// Keeps a whole number in the store under its text.
    StoreSet,
    /// Takes an `int` from what the store keeps under its text, giving what is
    /// left; refused when it keeps less ([`super::stage::spend`]).
    StoreSpend,
    /// The tick the host is on.
    Now,
    /// Cancels the task it is given.
    Cancel,
}

/// The host this tier answers for: what each of its members does, by the name the
/// prelude's binding of it is called by (`Console.print`), and how many ticks make
/// a second (`guest.tasks.rate`).
#[derive(Clone, Debug)]
pub struct Profile {
    pub members: BTreeMap<String, Member>,
    pub rate: i64,
}

impl Profile {
    /// The toy's: `Console.print`, `Store.get`, `Store.set`, `Store.spend`,
    /// `Clock.now` and `Task.cancel`, at the toy's rate.
    pub fn toy() -> Profile {
        let members = [
            ("Console.print", Member::Line),
            ("Store.get", Member::StoreGet),
            ("Store.set", Member::StoreSet),
            ("Store.spend", Member::StoreSpend),
            ("Clock.now", Member::Now),
            ("Task.cancel", Member::Cancel),
        ];
        Profile {
            members: members.map(|(n, m)| (n.to_string(), m)).into(),
            rate: i64::from(ToyHost.rate()),
        }
    }
}

/// What the toy's members read and write.
#[derive(Default)]
struct Host {
    lines: Vec<String>,
    /// Why the last run faulted, and where (`scripts/main.pta:9: …`), as the built
    /// tiers' modules say it through `guest.fault`.
    fault: Option<String>,
    /// Whether other mods run beside it, so a fault names the mod it is in, as the
    /// built tiers' router does ([`Router::said_by`]).
    several: bool,
    store: Store,
    now: i64,
    /// The tasks `Task.cancel` was given since a world last took them, each with
    /// the index of the mod whose world it is ([`mods`]).
    cancels: Vec<(usize, i64)>,
    /// How many of them there were at each open transaction's begin: one undone takes
    /// back the tasks it cancelled.
    cancel_marks: Vec<usize>,
    /// The toy's seeded draw: what `random(…)` gives.
    dice: super::stage::Dice,
    /// The toy's ledger: where stocks are kept.
    ledger: Ledger,
    /// What the runs sent past their mods, until the outermost run ends.
    outbox: super::outbox::Outbox,
    /// The task a world's pass is resuming, 0 outside one: what
    /// [`patina_link::generic::calls::CURRENT_TASK`] answers.
    current: i64,
    /// Each world a call entered in an open transaction, as it was.
    entered: super::entered::Entered<transaction::Saved>,
    /// The worlds an undone transaction entered, each as it was, until the mods'
    /// runner puts them back ([`mods`]), before anything reaches them again.
    undone: Vec<(usize, transaction::Saved)>,
}

/// A handler of an event: its body, how many of the event's values it takes, and
/// its unit. A handler of a trait's event (`on Weighs.tipped(w, by: int)`) that hears
/// one of the mod's own units raise it is given the raising thing first: `thing` is
/// that unit's offer ([`patina_link::generic::calls::offer_id`]).
#[derive(Clone, Debug)]
struct Hearer {
    body: String,
    takes: usize,
    unit: usize,
    thing: Option<u64>,
}

/// How many values a thing is on this tier: its handle, its lasting id and its
/// offer (narrow, as `CallAbi::functions` is given it).
const THING_VALUES: usize = 3;

/// The name this tier hears a trait's event by when another mod's offerer raised
/// it (`trait:Weighs.tipped`): its values are the raising thing's, then the event's.
fn trait_event_name(name: &str, event: &str) -> String {
    format!("trait:{name}.{event}")
}

/// A body a name runs, and what it gives back.
struct Runs {
    /// The function its code was lowered as.
    body: String,
    /// It gives back an `int` that can't fail: the run's answer.
    gives_int: bool,
}

/// A compiled script, running.
pub struct Interp<'c> {
    world: World<'c>,
    host: Rc<RefCell<Host>>,
    /// Each body a run may name, by the name.
    entries: BTreeMap<String, Runs>,
    /// The handlers of each event, by the name a wait knows it by (a raise's
    /// `core:door.opened`, a fired event's `host:knock`, another mod's raise of a
    /// trait's event [`trait_event_name`]), in the mod's order.
    heard: BTreeMap<String, Vec<Hearer>>,
    /// The units this world's carrier carries, on a host of many carriers: only
    /// their handlers hear. None for every unit.
    carried: Option<BTreeSet<usize>>,
    /// Each event's values, by that name.
    values: BTreeMap<String, Vec<Ty>>,
    /// The events the mod's code waits for, by that name.
    waited: BTreeSet<String>,
    /// The persisted vars: each unit's name, the var's, and the keys it is looked for under,
    /// the first the one it is saved under.
    saved: Vec<(String, String, Vec<String>)>,
    /// How much of the world's log the runner has read.
    seen: usize,
    /// Each waiting timer's code (`<timer>#body`, by its function id): its unit and
    /// the hidden var that holds its task, let go when the task ends (T5).
    timers: BTreeMap<u32, (String, String)>,
    /// The program's later versions, in order: what each swap takes up.
    next: Vec<&'c Compiled>,
    /// The version each unit's persisted vars are kept at, by unit, as the build
    /// links it (`GenericLinked::versions`); then the later versions'.
    kept_at: Vec<u16>,
    next_kept: Vec<Vec<u16>>,
    /// The script's units.
    units: &'c [UnitSig],
    /// The mod's index among the mods running together ([`mods`]); 0 alone.
    index: usize,
    /// What its cells in the ledger and its keys in the store are named by
    /// ([`Ledger::cell`]); nothing alone.
    prefix: String,
    /// The events that cross between it and other mods: none alone.
    crossing: mods::Crossing,
}

/// The prefix of an upgrade's old field's function, `patina.upgrade.old.<Unit>.<name>`
/// ([`patina_ir::lower::upgrade_old`]): the rest is the field's key in the store.
const UPGRADE_OLD: &str = "patina.upgrade.old.";

/// The version a build against no shape ledger keeps each unit's persisted vars at:
/// the first, for a unit that persists any; 0 for one that persists none.
fn first_kept(c: &Compiled) -> Vec<u16> {
    c.units
        .iter()
        .map(|u| u16::from(u.vars.iter().any(|v| v.persist)))
        .collect()
}

/// What the generic backend's link would give the module for finding carriers
/// ([`patina_link::generic::find`]): `patina.query.unit.<Unit>(region, within, x, y,
/// z)`, answered from the toy's spot ([`super::stage`]) as a list of entities, each
/// row its handle, its lasting id and no player. None for any other call.
pub(crate) fn find(
    name: &str,
    args: &[Val],
    mem: &mut Memory,
    heap: &mut u32,
) -> Option<Result<Vec<Val>, Trap>> {
    name.strip_prefix("patina.query.unit.")?;
    let handles = match args[0].i32() {
        0 => super::stage::all(),
        _ => super::stage::near([args[2].f64(), args[3].f64(), args[4].f64()], args[1].f64()),
    };
    let row = patina_ir::ENTITY_BYTES;
    let rows = patina_interp::world::alloc(heap, mem, row * handles.len() as u32 + 8, 8);
    for (i, h) in handles.iter().enumerate() {
        let at = rows + row * i as u32;
        let mut bytes = Vec::new();
        bytes.extend(h.to_le_bytes());
        bytes.extend(h.to_le_bytes());
        bytes.extend(0u64.to_le_bytes());
        if let Err(t) = mem.write(at, &bytes) {
            return Some(Err(t));
        }
    }
    Some(Ok(vec![
        Val::I32(rows as i32),
        Val::I32(handles.len() as i32),
    ]))
}

/// An op on a stock, answered from the toy's ledger as the toy answers the built
/// modules' `ledger` calls: each cell named as the generic backend names it, after
/// the mod's prefix ([`Ledger::cell`]). Its values are as
/// [`patina_ir::Inst::Conserved`] lists them; a held value that is spent faults.
fn ledger_op(
    ledger: &mut Ledger,
    prefix: &str,
    op: &patina_ir::ConservedOp,
    args: &[Val],
    mem: &Memory,
) -> Result<Vec<Val>, Trap> {
    use patina_ir::ConservedOp as Op;
    let spent = |e: super::ledger::Refused| Trap::Wasm(e.to_string());
    let var = |unit: &str, var: &str| Ledger::cell(prefix, &format!("{unit}.{var}"));
    let at = |unit: &str| Ledger::cell(prefix, &format!("{unit}.{}", text(mem, args[1], args[2])));
    let taken = |h: Option<u32>| match h {
        Some(h) => vec![Val::I32(-1), Val::I32(h as i32)],
        None => vec![Val::I32(0), Val::I32(0)],
    };
    Ok(match op {
        Op::Mint { .. } => vec![Val::I32(ledger.mint(args[0].i64()) as i32)],
        Op::Take { unit, var: v } => taken(ledger.take(&var(unit, v), args[1].i64())),
        Op::TakeAt { unit } => taken(ledger.take(&at(unit), args[3].i64())),
        Op::Put { unit, var: v } => {
            ledger
                .put(&var(unit, v), args[1].i32() as u32)
                .map_err(spent)?;
            vec![]
        }
        Op::PutAt { unit } => {
            ledger.put(&at(unit), args[3].i32() as u32).map_err(spent)?;
            vec![]
        }
        Op::ValueOf { unit, var: v } => vec![Val::I64(ledger.value(&var(unit, v)))],
        Op::ValueOfAt { unit } => vec![Val::I64(ledger.value(&at(unit)))],
        Op::Split => taken(
            ledger
                .split(args[0].i32() as u32, args[1].i64())
                .map_err(spent)?,
        ),
        Op::Merge => {
            (ledger.merge(args[0].i32() as u32, args[1].i32() as u32)).map_err(spent)?;
            vec![]
        }
        Op::Burn => {
            ledger.burn(args[0].i32() as u32).map_err(spent)?;
            vec![]
        }
        Op::HeldValue => vec![Val::I64(
            ledger.held_value(args[0].i32() as u32).map_err(spent)?,
        )],
    })
}

/// Why body `body` stopped, from the world's trap.
fn stop(t: Trap, body: &str) -> Stop {
    match t {
        Trap::Host(e) => Stop::Broken(e),
        Trap::OutOfFuel => Stop::Broken(format!("`{body}` never ends")),
        _ => Stop::Fault,
    }
}

/// A string the code handed over, as its pointer and length.
fn text(mem: &Memory, p: Val, n: Val) -> String {
    match mem.read(p.i32() as u32, n.i32() as u32) {
        Ok(b) => String::from_utf8_lossy(b).into_owned(),
        Err(_) => String::new(),
    }
}

/// An upgrade's old field of type `ty` (whose saved type is `saved`), read from what
/// the store keeps for it (`bytes`): whether it is there, then its flat values, as
/// the generic backend's `patina.upgrade.old.<Unit>.<name>` gives them. It is there
/// when the store keeps a value of that type: a number, a bool or text, its text
/// put on the heap, or an enum, by the name of one of its `cases`. Read here from the bytes, apart from the link's own reading.
fn old_field(
    bytes: Option<&[u8]>,
    ty: Ty,
    (saved, cases): (&str, &[String]),
    mem: &mut Memory,
    heap: &mut u32,
) -> Result<Vec<Val>, Trap> {
    use patina_ir::frame::{Stored, stored};
    let none = || {
        std::iter::once(Val::I32(0))
            .chain(patina_ir::lower::flat(ty).into_iter().map(Val::zero))
            .collect()
    };
    let Some((kept, value)) = bytes.and_then(patina_link::generic::persist::value_of) else {
        return Ok(none());
    };
    if kept != patina_link::carry::key(saved) || !patina_link::generic::releases::old_readable(ty) {
        return Ok(none());
    }
    // An enum is kept by its case's name: its key, then its values, here none.
    if let Ty::Enum(_) = ty {
        let key = value.get(..8).and_then(|k| <[u8; 8]>::try_from(k).ok());
        let case = key.and_then(|k| {
            let k = u64::from_le_bytes(k);
            (cases.iter()).position(|c| patina_link::carry::key(c) == k)
        });
        return Ok(case.map_or_else(none, |c| vec![Val::I32(1), Val::I32(c as i32)]));
    }
    let Some((u, used)) = varint(value) else {
        return Ok(none());
    };
    let vals = match stored(ty) {
        Stored::I64 => vec![Val::I64(((u >> 1) as i64) ^ -((u & 1) as i64))],
        Stored::F64 => match <[u8; 8]>::try_from(value) {
            Ok(b) => vec![Val::F64(f64::from_le_bytes(b))],
            Err(_) => return Ok(none()),
        },
        Stored::I32 => vec![Val::I32(u as i32)],
        _ => {
            let Some(text) = value.get(used..used + u as usize) else {
                return Ok(none());
            };
            let at = patina_interp::world::alloc(heap, mem, (text.len() as u32).max(1), 1);
            mem.write(at, text)?;
            vec![Val::I32(at as i32), Val::I32(text.len() as i32)]
        }
    };
    Ok(std::iter::once(Val::I32(1)).chain(vals).collect())
}

/// The unsigned varint `bytes` start with, and how many bytes it takes.
fn varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, b) in bytes.iter().enumerate().take(10) {
        v |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

impl<'c> Interp<'c> {
    /// The script `c`, with the store as `store` holds it: its persisted vars read
    /// from it.
    pub fn new(c: &'c Compiled, store: Store) -> Interp<'c> {
        let mut me = Interp::fresh(c, store);
        me.load_saved();
        me
    }

    /// Its persisted vars read from the store: each one's bytes on the heap, read
    /// into its unit's frame by its decoder. A var the store keeps nothing for, or
    /// keeps a value of a type it doesn't take, keeps its starting value.
    fn load_saved(&mut self) {
        use patina_link::generic::persist;
        for (unit, var, keys) in self.saved.clone() {
            let kept = keys.iter().find_map(|key| {
                let bytes = store::load(&self.host.borrow().store, key)?;
                Some((key, bytes))
            });
            let Some((key, bytes)) = kept else { continue };
            let frame = self.world.m.host.frames[self.world.mod_.unit(&unit)].0;
            let m = &mut self.world.m;
            let at = m.host.alloc_bytes(&mut m.mem, &bytes);
            let args = [
                Val::I32(at as i32),
                Val::I32(bytes.len() as i32),
                Val::I32(frame as i32),
            ];
            if let Err(t) = m.call(&persist::decoder_name(&unit, &var), &args) {
                self.host.borrow_mut().fault = Some(format!("`{key}` read from the store: {t:?}"));
            }
        }
    }

    /// The name the host's store keeps the mod's `key` under.
    fn kept_as(&self, key: &str) -> String {
        Ledger::cell(&self.prefix, key)
    }

    /// Persisted var `var` of unit `unit`, as its encoder writes it for the store.
    fn saved_bytes(&mut self, unit: &str, var: &str) -> Result<Vec<u8>, Trap> {
        let frame = self.world.m.host.frames[self.world.mod_.unit(unit)].0;
        let name = patina_link::generic::persist::encoder_name(unit, var);
        let r = self.world.m.call(&name, &[Val::I32(frame as i32)])?;
        let bytes = self
            .world
            .m
            .mem
            .read(r[0].i32() as u32, r[1].i32() as u32)?;
        Ok(bytes.to_vec())
    }

    /// The first of `versions` (a program's versions, compiled), with the store as
    /// `store` holds it; each swap takes up the next. Each version's persisted vars
    /// are kept at the first version, as a build against no shape ledger keeps them.
    pub fn versions(versions: &'c [Compiled], store: Store) -> Interp<'c> {
        let kept = versions.iter().map(first_kept).collect();
        let mut me = Interp::fresh(&versions[0], store);
        me.load_saved();
        me.next = versions[1..].iter().collect();
        me.next_kept = kept;
        me.next_kept.remove(0);
        me
    }

    /// [`Interp::versions`], each version's persisted vars kept at the versions
    /// `kept_at` gives it, by unit (its build's `GenericLinked::versions`): a unit
    /// whose store kept an older version runs its upgrade when it starts.
    pub fn released(
        versions: &'c [Compiled],
        mut kept_at: Vec<Vec<u16>>,
        store: Store,
    ) -> Result<Interp<'c>, String> {
        let mut me = Interp::fresh(&versions[0], store);
        if !kept_at.is_empty() {
            me.kept_at = kept_at.remove(0);
        }
        me.next_kept = kept_at;
        me.load_saved();
        me.upgrade()?;
        me.next = versions[1..].iter().collect();
        Ok(me)
    }

    /// Each unit whose store kept its persisted vars at a version older than this
    /// build's runs its `upgrade(old)`, once, after they are loaded.
    fn upgrade(&mut self) -> Result<(), String> {
        for (ci, u) in self.units.iter().enumerate() {
            let now = self.kept_at.get(ci).copied().unwrap_or(0);
            if u.upgrade.is_none() || now == 0 {
                continue;
            }
            let key = self.kept_as(&patina_link::generic::releases::version_key(u));
            let kept = store::get(&self.host.borrow().store, &key);
            if kept.is_some_and(|v| v < i64::from(now)) {
                let body = format!("{}.upgrade", u.name);
                self.world
                    .call(&body, &[])
                    .map_err(|t| format!("`{body}`: {t:?}"))?;
            }
        }
        Ok(())
    }

    /// The script `c`, every var at its starting value.
    fn fresh(c: &'c Compiled, store: Store) -> Interp<'c> {
        let host = Rc::new(RefCell::new(Host {
            store,
            ..Host::default()
        }));
        let mut me = Interp::on(c, host, 0, "", &Profile::toy());
        me.answer_own_finds(c);
        me
    }

    /// A mod alone's finds by trait answered as the built tiers' host answers them
    /// (`mods.things`, `mods.things-near`): from its own call table's offers, as the
    /// router lists a mod registered alone ([`Router::alone`]). Every other call is
    /// answered as before.
    ///
    /// [`Router::alone`]: patina_link::generic::calls::Router::alone
    fn answer_own_finds(&mut self, c: &Compiled) {
        use patina_link::generic::calls::{self, CallAbi, OwnOffers};
        // The table `compile` makes for the mod, whose code is named by no mod.
        let abi = CallAbi {
            mod_id: "",
            prelude: &c.prelude,
            units: &c.units,
            foreign: &[],
            own: OwnOffers::Remote,
            by_handle: false,
            answers: false,
            carriers: false,
            near: true,
            structs: false,
        };
        let offers = abi.table(&c.module).offers;
        let Some(mut before) = self.world.m.host.calls.take() else {
            return;
        };
        self.world.m.host.calls = Some(Box::new(move |name, args, mem, heap| {
            if name != calls::THINGS && name != calls::THINGS_NEAR {
                return before(name, args, mem, heap);
            }
            let find = args[0].i64() as u64;
            // On the toy's one spot, at the origin: none on another handle, and
            // near a place, all or none.
            let here = match name == calls::THINGS {
                true => args[1].i32() == 0 || args[2].i64() == 0,
                false => {
                    let place = [args[1].f64(), args[2].f64(), args[3].f64()];
                    !super::stage::near(place, args[4].f64()).is_empty()
                }
            };
            let units: Vec<u64> = (offers.iter())
                .filter(|o| here && o.find == find)
                .map(|o| o.unit)
                .collect();
            let p = patina_interp::world::alloc(heap, mem, (units.len() as u32 * 16).max(8), 8);
            for (k, unit) in units.iter().enumerate() {
                let at = p + 16 * k as u32;
                let row = mem
                    .write(at, &0u64.to_le_bytes())
                    .and_then(|()| mem.write(at + 8, &unit.to_le_bytes()));
                if let Err(e) = row {
                    return Some(Err(e));
                }
            }
            Some(Ok(vec![Val::I32(p as i32), Val::I32(units.len() as i32)]))
        }));
    }

    /// The script `c`, every var at its starting value, its members answered from
    /// `host` as `profile` says, which mods running together share; `index` is the
    /// world's among them, and `prefix` what its cells are named by in the ledger
    /// ([`Ledger::cell`]).
    fn on(
        c: &'c Compiled,
        host: Rc<RefCell<Host>>,
        index: usize,
        prefix: &str,
        profile: &Profile,
    ) -> Interp<'c> {
        let mod_id = prefix.to_string();
        let mut world = World::new(c);
        world.m.host.rate = profile.rate;
        let members = profile.members.clone();
        let h = host.clone();
        world.m.host.hook = Some(Box::new(move |name, args, mem| {
            // A call that can fail is a transaction inside the run's.
            match name {
                "run_begin" => {
                    transaction::begin(&h);
                    return Some(vec![]);
                }
                "run_end" => {
                    transaction::end(&h, args[0].i32() != 0);
                    return Some(vec![]);
                }
                _ => {}
            }
            let mut h = h.borrow_mut();
            match members.get(name)? {
                Member::Line => {
                    h.lines.push(text(mem, args[0], args[1]));
                    Some(vec![])
                }
                Member::StoreGet => {
                    Some(match store::get(&h.store, &text(mem, args[0], args[1])) {
                        Some(v) => vec![Val::I32(1), Val::I64(v)],
                        None => vec![Val::I32(0), Val::I64(0)],
                    })
                }
                Member::StoreSet => {
                    store::set(&mut h.store, &text(mem, args[0], args[1]), args[2].i64());
                    Some(vec![])
                }
                // Refused already, by the refusals hook, when it keeps less.
                Member::StoreSpend => {
                    let key = text(mem, args[0], args[1]);
                    let left = super::stage::spend(&mut h.store, &key, args[2].i64());
                    Some(vec![Val::I64(left.unwrap_or_default())])
                }
                Member::Now => Some(vec![Val::I64(h.now)]),
                Member::Cancel => {
                    h.cancels.push((index, args[0].i64()));
                    Some(vec![])
                }
            }
        }));
        // `Store.spend`, refused when the store keeps less: the run faults at the
        // call, as the built tiers' glue reads the toy's refusal.
        let (h, members) = (host.clone(), profile.members.clone());
        world.m.host.refusals = Some(Box::new(move |name, args, mem| {
            let Some(Member::StoreSpend) = members.get(name) else {
                return None;
            };
            let key = text(mem, args[0], args[1]);
            let mut kept = h.borrow().store.clone();
            super::stage::spend(&mut kept, &key, args[2].i64()).err()
        }));
        let (h, prefix) = (host.clone(), prefix.to_string());
        world.m.host.ledger = Some(Box::new(move |op, args, mem| {
            let mut h = h.borrow_mut();
            let r = ledger_op(&mut h.ledger, &prefix, op, args, mem);
            // What the ledger refuses traps the run, saying why.
            if let Err(Trap::Wasm(why)) = &r {
                h.fault = Some(why.clone());
            }
            r
        }));
        let h = host.clone();
        world.m.host.on_print = Some(Box::new(move |level, line| {
            let words = patina_ir::print_level_words(usize::from(level));
            h.borrow_mut().lines.push(format!("{words}{line}"));
        }));
        // `random(…)`: the toy's draw, as `guest.random` answers the built tiers.
        let h = host.clone();
        world.m.host.ops = Some(Box::new(move |op, args, _, _| {
            (op.name == patina_ir::host_ops::RANDOM).then(|| {
                let site = op.int(0).unwrap_or_default();
                vec![Val::I64(h.borrow_mut().dice.draw(
                    site,
                    args[0].i64(),
                    args[1].i64(),
                ))]
            })
        }));
        // An upgrade's `old.…`: what the store kept under the var's key, as the
        // generic backend's `patina.upgrade.old.<Unit>.<name>` reads it.
        let h = host.clone();
        let olds: BTreeMap<String, (Ty, String, Vec<String>)> = (c.units.iter())
            .filter_map(|u| u.upgrade.as_ref().map(|up| (u, up)))
            .flat_map(|(u, up)| {
                up.old_fields.iter().map(|(name, ty)| {
                    let saved = patina_link::carry::saved_type(*ty, &c.prelude);
                    let cases = match ty {
                        Ty::Enum(i) => c.prelude.enums[usize::from(*i)].cases.clone(),
                        _ => Vec::new(),
                    };
                    (format!("{}.{name}", u.name), (*ty, saved, cases))
                })
            })
            .collect();
        let prefix = mod_id.clone();
        world.m.host.calls = Some(Box::new(move |name, args, mem, heap| {
            match name.strip_prefix(UPGRADE_OLD) {
                Some(key) => {
                    let (ty, saved, cases) = olds.get(key)?;
                    let kept = Ledger::cell(&prefix, key);
                    let bytes = store::load(&h.borrow().store, &kept);
                    Some(old_field(bytes.as_deref(), *ty, (saved, cases), mem, heap))
                }
                None => find(name, args, mem, heap),
            }
        }));

        let mut entries = BTreeMap::new();
        let mut heard: BTreeMap<String, Vec<Hearer>> = BTreeMap::new();
        let mut values = BTreeMap::new();
        let prelude = &c.prelude;
        for name in prelude.surface.events.keys() {
            if let Some(e) = prelude.event(name) {
                let tys = e.params.iter().map(|p| p.ty).collect();
                values.insert(patina_sema::host_event_name(name), tys);
            }
        }
        let mut saved = Vec::new();
        let mut timers = BTreeMap::new();
        let units: &'c [UnitSig] = &c.units;
        for (ci, u) in units.iter().enumerate() {
            for h in u.handlers.iter().filter(|h| h.every.is_some()) {
                let body = patina_sema::timer_body_name(&h.qualified);
                let var = patina_sema::timer_task_var(&h.qualified);
                if u.fns.iter().any(|f| f.qualified == body) && u.vars.iter().any(|v| v.name == var)
                {
                    let id = patina_ir::suspend::function_id(&body);
                    timers.insert(id, (u.name.clone(), var));
                }
            }
            for b in c.bodies.iter().filter(|b| b.unit == ci) {
                // A timer's code is named by its handler (`Counter.tick`).
                let name = u
                    .fns
                    .iter()
                    .find(|f| f.qualified == b.qualified)
                    .and_then(|f| f.timer)
                    .map_or(b.qualified.clone(), |h| u.handlers[h].qualified.clone());
                let gives_int = b.typed.ret == Ty::Int
                    && b.typed.fails.is_none()
                    && b.lowered.function.results.len() == 1;
                entries.insert(
                    name,
                    Runs {
                        body: b.qualified.clone(),
                        gives_int,
                    },
                );
            }
            for e in &u.events {
                let tys = e.params.iter().map(|(_, t)| *t).collect();
                values.insert(patina_sema::raise_name(prelude, &u.name, &e.name), tys);
            }
            for h in &u.handlers {
                // A trait's event: heard as each of the mod's own units that offers
                // the trait raises it, and, from other mods, by its own name.
                if let Some((owner, ev)) = &h.script
                    && let Some(name) = patina_sema::items::owner_trait(owner)
                {
                    let Some(b) = c.bodies.iter().find(|b| b.qualified == h.qualified) else {
                        continue;
                    };
                    let Some(t) = prelude.trait_named(name) else {
                        continue;
                    };
                    let takes =
                        b.lowered.function.params.len() - patina_ir::lower::HANDLER_PREFIX.len();
                    for o in units
                        .iter()
                        .filter(|o| o.offers.iter().any(|(x, _)| *x == t))
                    {
                        if !o.events.iter().any(|e| e.name == *ev) {
                            continue;
                        }
                        let offer =
                            patina_link::generic::calls::offer_id(prelude, &mod_id, &o.name);
                        heard
                            .entry(patina_sema::raise_name(prelude, &o.name, ev))
                            .or_default()
                            .push(Hearer {
                                body: b.qualified.clone(),
                                takes: takes.saturating_sub(THING_VALUES),
                                unit: ci,
                                thing: (takes > 0).then_some(offer),
                            });
                    }
                    if let Some(e) = prelude.traits[t as usize]
                        .events
                        .iter()
                        .find(|e| e.name == *ev)
                    {
                        let mut tys = vec![Ty::Thing(t)];
                        tys.extend(e.params.iter().map(|(_, ty)| *ty));
                        let event = trait_event_name(name, ev);
                        values.insert(event.clone(), tys);
                        heard.entry(event).or_default().push(Hearer {
                            body: b.qualified.clone(),
                            takes,
                            unit: ci,
                            thing: None,
                        });
                    }
                    continue;
                }
                let event = match &h.script {
                    Some((unit, event)) => patina_sema::raise_name(prelude, unit, event),
                    // A handler of an event the host fires.
                    None if h.every.is_none() && prelude.surface.events.contains_key(&h.event) => {
                        patina_sema::host_event_name(&h.event)
                    }
                    None => continue,
                };
                let Some(b) = c.bodies.iter().find(|b| b.qualified == h.qualified) else {
                    continue;
                };
                let takes =
                    b.lowered.function.params.len() - patina_ir::lower::HANDLER_PREFIX.len();
                heard.entry(event).or_default().push(Hearer {
                    body: b.qualified.clone(),
                    takes,
                    unit: ci,
                    thing: None,
                });
            }
            for v in u.vars.iter().filter(|v| v.persist) {
                let keys = (patina_link::generic::guest::keys(u, v).iter())
                    .map(|k| Ledger::cell(&mod_id, k))
                    .collect();
                saved.push((u.name.clone(), v.name.clone(), keys));
            }
        }
        let waited =
            patina_link::scan::called_with_prefix(&c.module, patina_ir::lower::task_rt::EVENT_TAKE)
                .into_iter()
                .collect();
        Interp {
            world,
            host,
            entries,
            heard,
            carried: None,
            values,
            waited,
            saved,
            seen: 0,
            timers,
            next: Vec::new(),
            prefix: mod_id,
            kept_at: first_kept(c),
            next_kept: Vec::new(),
            units,
            index,
            crossing: mods::Crossing::default(),
        }
    }

    /// What the mod's code said of its fault, kept for the host to show.
    fn say_fault(&self, why: String) {
        let mut h = self.host.borrow_mut();
        h.fault = Some(match h.several {
            true => format!("in `{}`, {why}", self.prefix),
            false => why,
        });
    }

    /// Why body `body` stopped, from the world's trap; a fault the code foresaw is
    /// kept, said as the built tiers' modules say it: its file and line, then why.
    fn stopped(&self, t: Trap, body: &str) -> Stop {
        // A fault of the runtime's own has no site (line 0): its reason alone, as the
        // built tiers' task runtime says it (`patina.host.fail_here`).
        if let Trap::Fault { reason, file, line } = &t {
            let path = self.world.m.module.files.get(*file as usize);
            let why = match path {
                Some(f) if *line > 0 => format!("{}:{line}: {reason}", f.path),
                _ => reason.clone(),
            };
            self.say_fault(why);
        }
        stop(t, body)
    }

    /// Call body `body` with the values `args`, as the world runs a body.
    fn call(&mut self, body: &str, args: &[Val]) -> Result<Vec<Val>, Stop> {
        self.world.m.fuel = 10_000_000;
        let out = self
            .world
            .call(body, args)
            .map_err(|t| self.stopped(t, body));
        self.settle();
        out
    }

    /// The tasks a body started join the world's, and the ones it cancelled are
    /// marked: both are seen at the next resume.
    fn settle(&mut self) {
        let started: Vec<_> = self.world.m.host.spawned.drain(..).collect();
        self.world.tasks.extend(started);
        let mine: Vec<i64> = {
            let mut h = self.host.borrow_mut();
            let (mine, others) = std::mem::take(&mut h.cancels)
                .into_iter()
                .partition(|(m, _)| *m == self.index);
            h.cancels = others;
            mine.into_iter().map(|(_, id)| id).collect()
        };
        for id in mine {
            self.world.cancel(id);
        }
    }

    /// `old`'s paused calls taken over ([`World::take_tasks`]). A waiting timer whose
    /// task was dropped is let go: it runs again (T5).
    fn take_tasks(&mut self, old: &mut World<'_>) {
        self.world.take_tasks(old);
        for (unit, var) in self.timers.values() {
            let task = self.world.var(unit, var)[0].i64();
            if !self.world.tasks.iter().any(|t| t.id == task) {
                self.world.set_var(unit, var, &[Val::I64(0)]);
            }
        }
    }

    /// The backend's pass ([`patina_link::generic::paused`]): the tasks due at `now`,
    /// chosen before any runs, each resumed in the order they were started. One that
    /// ended lets its waiting timer go (T5).
    fn pass(&mut self, now: i64) -> Result<(), Stop> {
        self.world.m.host.now = now;
        let due: Vec<i64> = (self.world.tasks.iter())
            .filter(|t| {
                t.fresh
                    || t.cancelled
                    || t.every
                    || t.events.woke.is_some()
                    || (0..=now).contains(&t.wake_at)
            })
            .map(|t| t.id)
            .collect();
        for id in due {
            let Some(task) = self.world.tasks.iter().find(|t| t.id == id) else {
                continue;
            };
            let outer = task.stack.first().map(|f| f.function);
            self.world.m.fuel = 10_000_000;
            self.host.borrow_mut().current = id;
            let r = self
                .world
                .resume(id)
                .map_err(|t| self.stopped(t, "a resumed call"));
            self.host.borrow_mut().current = 0;
            self.settle();
            if let (Resumed::Finished | Resumed::Cancelled, Some((unit, var))) =
                (r?, outer.and_then(|f| self.timers.get(&f)))
            {
                self.world.set_var(unit, var, &[Val::I64(0)]);
            }
        }
        Ok(())
    }

    /// `f` (a run, a resume, the firing of an event) as a transaction of the
    /// toy's ledger, then [`Interp::finish`]: a run that faults is undone.
    fn transaction<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Stop>) -> Result<T, Stop> {
        transaction::begin(&self.host);
        let r = f(self).and_then(|v| self.finish().map(|()| v));
        if r.is_err() {
            transaction::abort(&self.host);
        }
        r
    }

    /// After a run or a resume: what it raised heard, its transaction of the ledger
    /// ended (a run that would lose a stock faults, and keeps nothing), and the
    /// persisted vars saved.
    fn finish(&mut self) -> Result<(), Stop> {
        self.hear()?;
        if !transaction::end(&self.host, true) {
            let why = patina_link::generic::transactions::HELD_AT_END;
            self.say_fault(why.into());
            return Err(Stop::Fault);
        }
        for (unit, var, keys) in self.saved.clone() {
            let key = &keys[0];
            let bytes = self
                .saved_bytes(&unit, &var)
                .map_err(|t| Stop::Broken(format!("`{key}` written for the store: {t:?}")))?;
            store::save(&mut self.host.borrow_mut().store, key, bytes);
        }
        // Beside them, the version they are kept at.
        for (ci, u) in self.units.iter().enumerate() {
            if let Some(&v) = self.kept_at.get(ci).filter(|v| **v > 0) {
                let key = self.kept_as(&patina_link::generic::releases::version_key(u));
                store::set(&mut self.host.borrow_mut().store, &key, i64::from(v));
            }
        }
        Ok(())
    }

    /// Hear every event raised since the log was last read: each one's handlers,
    /// in turn, and what they raise after; then the paused calls that wait for it
    /// are woken by it. What a nested run raised is dropped when the run failed:
    /// its begin marks the queue's length, its end cuts back to it.
    fn hear(&mut self) -> Result<(), Stop> {
        self.hear_from(VecDeque::new())
    }

    /// [`Interp::hear`], the queue starting with `queue`: each event's name (as
    /// [`Interp::heard`] keys it), its flat values, and where the log stood when it
    /// was raised.
    fn hear_from(&mut self, mut queue: VecDeque<(String, Vec<Val>, usize)>) -> Result<(), Stop> {
        let mut marks = Vec::new();
        loop {
            let log = &self.world.m.host.log;
            while self.seen < log.len() {
                let e = &log[self.seen];
                let at = self.seen;
                self.seen += 1;
                match e.name.as_str() {
                    "run_begin" => marks.push(queue.len()),
                    "run_end" => {
                        let mark = marks.pop().unwrap_or(0);
                        if e.args.first().is_some_and(|ok| ok.i32() == 0) {
                            queue.truncate(mark);
                        }
                    }
                    name => {
                        if let Some((unit, event)) =
                            name.strip_prefix("emit:").and_then(|n| n.split_once('.'))
                        {
                            // The subject first, then the values the event carries.
                            let args = e.args[1..].to_vec();
                            let name =
                                patina_sema::raise_name(&self.world.mod_.prelude, unit, event);
                            queue.push_back((name, args, at));
                        }
                    }
                }
            }
            let Some((event, args, at)) = queue.pop_front() else {
                return Ok(());
            };
            let hearers = self.heard.get(&event).cloned().unwrap_or_default();
            // The world's carrier, which a trait's handlers are given the raising
            // thing on (the toy's one spot is 0).
            let handle = self.world.m.host.carrier.unwrap_or(0);
            let thing = |offer: u64| [Val::I64(handle), Val::I64(handle), Val::I64(offer as i64)];
            for h in hearers {
                if self.carried.as_ref().is_none_or(|c| c.contains(&h.unit)) {
                    let mut given = match h.thing {
                        Some(offer) => thing(offer).to_vec(),
                        None => Vec::new(),
                    };
                    given.extend_from_slice(&args[..h.takes.min(args.len())]);
                    self.call(&h.body, &given)?;
                }
            }
            // Told to the host for other mods as a trait's event, as `mods.raise`
            // tells it: the raising thing's bytes, then the values'.
            if let Some((offer, ids)) = self.crossing.as_traits.get(&event) {
                let mut tys = vec![Ty::Thing(0)];
                tys.extend(self.values.get(&event).cloned().unwrap_or_default());
                let mut vals = thing(*offer).to_vec();
                vals.extend(args.iter().cloned());
                let bytes =
                    super::values::encode(&tys, &vals, &self.world.m.mem).map_err(Stop::Broken)?;
                for id in ids {
                    self.host
                        .borrow_mut()
                        .outbox
                        .send(super::outbox::Sent::Raised {
                            from: self.index,
                            event: *id,
                            handle: handle as u64,
                            payload: bytes.clone(),
                        });
                }
            }
            let told = self.crossing.told.get(&event).copied();
            if self.waited.contains(&event) || told.is_some() {
                let tys = self.values.get(&event).cloned().unwrap_or_default();
                let bytes =
                    super::values::encode(&tys, &args, &self.world.m.mem).map_err(Stop::Broken)?;
                if self.waited.contains(&event) {
                    let key = patina_host::fnv1a(event.as_bytes(), patina_host::FNV_OFFSET) as i64;
                    self.world.deliver(key, at, &bytes);
                    // Sent for the waits on other carriers, as the generic backend's
                    // run sends it ([`patina_ir::carrier_event_key`]).
                    if let Some(h) = self.world.m.host.carrier {
                        let key = patina_ir::carrier_event_key(h, key) as u64;
                        let payload = bytes.clone();
                        let sent = super::outbox::Sent::Answer { key, payload };
                        self.host.borrow_mut().outbox.send(sent);
                    }
                }
                // Told to the host for other mods, as `mods.raise` tells it: about the
                // world's carrier, on a host of many (the toy's one spot is 0).
                if let Some(id) = told {
                    let handle = self.world.m.host.carrier.map_or(0, |h| h as u64);
                    // And on its carrier's key, for other mods' waits, as the generic
                    // backend's run sends it: the id is the hash of their name for it.
                    let key = patina_ir::carrier_event_key(handle as i64, id as i64) as u64;
                    let mut host = self.host.borrow_mut();
                    host.outbox.send(super::outbox::Sent::Raised {
                        from: self.index,
                        event: id,
                        handle,
                        payload: bytes.clone(),
                    });
                    let payload = bytes;
                    host.outbox
                        .send(super::outbox::Sent::Answer { key, payload });
                }
            }
        }
    }

    /// What the world's mod shares with others ([`mods::Crossing`]): its waits for
    /// their events wait for the signals their runs send.
    fn cross(&mut self, crossing: &mods::Crossing) {
        self.crossing = crossing.clone();
        self.world.m.host.mod_waits.clone_from(&crossing.waits);
    }

    /// Another mod's event of id `event`, its values `payload`'s wire bytes, as the
    /// built modules' `hear` takes it (about the toy's one spot, `_handle` 0): its
    /// handlers here hear it, in a run of its own. An event the mod doesn't hear
    /// does nothing.
    fn hear_foreign(&mut self, event: u64, _handle: u64, payload: &[u8]) -> Result<(), Stop> {
        let Some((name, tys)) = self.crossing.heard.get(&event).cloned() else {
            return Ok(());
        };
        self.transaction(|me| {
            let vals = super::values::decode(&tys, payload, &mut me.world).map_err(Stop::Broken)?;
            let at = me.world.log_len();
            me.hear_from(VecDeque::from([(name, vals, at)]))
        })
    }

    /// The host's event `event`, fired with the values `payload` holds: its
    /// handlers hear it, and the paused calls that wait for it are woken.
    fn fire_event(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        let name = patina_sema::host_event_name(event);
        let Some(tys) = self.values.get(&name).cloned() else {
            return Ok(());
        };
        let vals = super::values::decode(&tys, payload, &mut self.world).map_err(Stop::Broken)?;
        let at = self.world.log_len();
        self.hear_from(VecDeque::from([(name, vals, at)]))
    }
}

impl Tier for Interp<'_> {
    fn set_now(&mut self, tick: i64) {
        self.host.borrow_mut().now = tick;
        self.world.m.host.now = tick;
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        let Some(runs) = self.entries.get(entry) else {
            return Err(Stop::Broken(format!("the mod has no body `{entry}`")));
        };
        let (body, gives_int) = (runs.body.clone(), runs.gives_int);
        let out = self.transaction(|me| me.call(&body, &[]))?;
        Ok(if gives_int { out[0].i64() } else { 0 })
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        self.transaction(|me| me.pass(now))
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        self.transaction(|me| me.fire_event(event, payload))
    }

    fn wake(&self) -> i64 {
        let tasks = &self.world.tasks;
        if tasks
            .iter()
            .any(|t| t.fresh || t.cancelled || t.every || t.events.woke.is_some())
        {
            return 0;
        }
        tasks
            .iter()
            .map(|t| t.wake_at)
            .filter(|at| *at >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn swap(&mut self, moves: &[patina_link::carry::CellMove]) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a swap with no next version".into());
        }
        for m in moves {
            self.host.borrow_mut().ledger.rename(&m.from, &m.to);
        }
        let c = self.next.remove(0);
        let mut fresh = Interp::fresh(c, BTreeMap::new());
        {
            let (mut to, mut from) = (fresh.host.borrow_mut(), self.host.borrow_mut());
            to.store = std::mem::take(&mut from.store);
            to.lines = std::mem::take(&mut from.lines);
            to.now = from.now;
            to.dice = from.dice.clone();
            to.ledger = from.ledger.clone();
        }
        fresh.world.m.host.now = self.world.m.host.now;
        swap::carry_vars((self.units, &self.world), (fresh.units, &mut fresh.world))?;
        fresh.take_tasks(&mut self.world);
        fresh.next = std::mem::take(&mut self.next);
        fresh.next_kept = std::mem::take(&mut self.next_kept);
        if !fresh.next_kept.is_empty() {
            fresh.kept_at = fresh.next_kept.remove(0);
        }
        *self = fresh;
        Ok(())
    }

    fn decline(&mut self) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a swap with no next version".into());
        }
        self.next.remove(0);
        if !self.next_kept.is_empty() {
            self.next_kept.remove(0);
        }
        Ok(())
    }

    fn release(&mut self) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a release with no next version".into());
        }
        let c = self.next.remove(0);
        let mut fresh = Interp::fresh(c, BTreeMap::new());
        {
            let (mut to, mut from) = (fresh.host.borrow_mut(), self.host.borrow_mut());
            to.store = std::mem::take(&mut from.store);
            to.lines = std::mem::take(&mut from.lines);
            to.now = from.now;
            to.dice = from.dice.clone();
            to.ledger = from.ledger.clone();
        }
        fresh.world.m.host.now = self.world.m.host.now;
        fresh.next = std::mem::take(&mut self.next);
        fresh.next_kept = std::mem::take(&mut self.next_kept);
        if !fresh.next_kept.is_empty() {
            fresh.kept_at = fresh.next_kept.remove(0);
        }
        fresh.load_saved();
        fresh.upgrade()?;
        *self = fresh;
        Ok(())
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.host.borrow_mut().lines)
    }

    fn take_fault(&mut self) -> Option<String> {
        self.host.borrow_mut().fault.take()
    }

    fn store(&self) -> Store {
        self.host.borrow().store.clone()
    }

    fn ledger(&self) -> BTreeMap<String, i64> {
        self.host.borrow().ledger.cells()
    }
}
