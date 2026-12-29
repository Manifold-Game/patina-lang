//! Tier 2: the built components' core modules, run on wasmi.
//!
//! What the generic backend linked runs here as the toy host would run it: each
//! module imports the toy's WIT functions the canonical ABI's way and exports
//! `run(entry: string) -> s64`, `resume(now: s64)`, `fire(event: string, payload:
//! list<u8>)`, `serve`, `save-state`, `load-state`, `cabi_realloc` and its memory.
//! This tier answers each import from the WIT's core signature alone
//! (`store.get`'s `option<s64>` comes back through a return area: a flag byte, then
//! the value at eight), and calls the exports; the module itself loads and saves
//! persisted vars, hears what a body raised, keeps its paused calls and says when
//! they are due (`tasks.wake`). A reload is the host's: each mod's state saved,
//! fresh instances, the states loaded. A test crate runs the components themselves
//! on wasmtime, which checks the components' glue too.
//!
//! Several mods run in one store, one instance each ([`crate::mods`]): a module's
//! `mods.call` is routed by the [`Router`] to the instance that serves it, whose
//! `serve` runs inside the call; `mods.loaded` and `mods.things` are the router's
//! answers. A call back into a mod that is running traps, and so does the caller.
//! What a run sends waits in the [`Outbox`] until the outermost run
//! ends: an event (`mods.raise`) then goes to each handler that hears it, through its
//! mod's `hear`; an answer to a paused call (`tasks.send`) to each mod that listens for
//! its key (`tasks.listen`), through its `deliver`.
//!
//! The module begins and ends each run's transaction itself
//! (`transactions.begin`, `transactions.end`); a run that traps leaves it open, and this tier
//! undoes it ([`Ledger::abort`]). A call into another mod is part of the caller's
//! transaction: the callee's state is kept before the first call into it
//! ([`Entered`]), and put back when the transaction is undone.

mod states;

use std::collections::BTreeMap;

use patina_link::generic::calls::{CallTable, Routed, Router};
use patina_link::generic::sites::SiteTable;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

use super::entered::Entered;
use super::ledger::Ledger;
use super::outbox::{Outbox, Sent};
use super::{Stop, Tier};

/// `serve(unit, function, handle, args, len) -> answer`: the core function of a
/// mod's `serve` export, giving its return area: the result's case, then its bytes'
/// place and length.
type Serve = TypedFunc<(i64, i64, i64, i32, i32), i32>;

/// One mod's exports.
#[derive(Clone)]
struct Exports {
    memory: Memory,
    run: TypedFunc<(i32, i32), i64>,
    resume: TypedFunc<i64, ()>,
    fire: TypedFunc<(i32, i32, i32, i32), ()>,
    /// `hear(event, handle, payload, len)`: another mod's event.
    hear: TypedFunc<(i64, i64, i32, i32), ()>,
    /// `deliver(key, payload, len)`: an answer the mod listens for.
    deliver: TypedFunc<(i64, i32, i32), ()>,
    serve: Option<Serve>,
    save_state: TypedFunc<(), i32>,
    load_state: TypedFunc<(i32, i32), ()>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

/// What the toy's imports read and write.
struct Host {
    lines: Vec<String>,
    /// What a module said through `console.fault` before it trapped: its site's
    /// place in its mod's site table, then its reason.
    fault: Option<String>,
    /// Each mod's site table, which a fault's site is read in.
    sites: Vec<SiteTable>,
    store: crate::run::store::Store,
    now: i64,
    /// What each mod last gave `tasks.wake`.
    wakes: Vec<i64>,
    router: Router,
    mods: Vec<Exports>,
    /// Each mod's module, and its spare instances: each runs a struct's function while
    /// the mod is running ([`Router::enter_routed`]).
    modules: Vec<Module>,
    spares: Vec<Vec<Exports>>,
    /// The toy's seeded draw (`random.draw`).
    dice: super::stage::Dice,
    /// The toy's ledger, and what each mod's cells in it, and its `saved` vars' keys in
    /// the store, are named by ([`Ledger::cell`]).
    ledger: Ledger,
    prefixes: Vec<String>,
    /// What the runs sent past their mods, until the outermost run ends.
    outbox: Outbox,
    /// The keys each mod's paused calls wait for an answer on (`tasks.listen`).
    listening: Vec<Vec<u64>>,
    /// Each mod a call entered in an open transaction, as it was.
    entered: Entered<Vec<u8>>,
}

/// The core modules, instantiated.
pub struct Wasm {
    engine: Engine,
    /// Each mod's module's bytes, for a reload's fresh instances.
    cores: Vec<Vec<u8>>,
    /// Each mod's id: what a body is named by (`door::Door.start`); one mod alone
    /// is named by nothing.
    ids: Vec<String>,
    /// The program's later versions' modules, each with its call table, in order:
    /// what each swap takes up.
    next: Vec<(Vec<u8>, CallTable)>,
    store: Store<Host>,
}

/// The interfaces of `toy:host@0.1.0`, as the core module imports them.
const CONSOLE: &str = "toy:host/console@0.1.0";
const STORE: &str = "toy:host/store@0.1.0";
const CLOCK: &str = "toy:host/clock@0.1.0";
const TASKS: &str = "toy:host/tasks@0.1.0";
const RANDOM: &str = "toy:host/random@0.1.0";
const FIND: &str = "toy:host/find@0.1.0";
const MODS: &str = "toy:host/mods@0.1.0";
const LEDGER: &str = "toy:host/ledger@0.1.0";
const TRANSACTIONS: &str = "toy:host/transactions@0.1.0";

fn memory(caller: &Caller<'_, Host>) -> Result<Memory, wasmi::Error> {
    caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| wasmi::Error::new("the module exports no memory"))
}

/// The `n` bytes at `p` of the caller's memory.
fn bytes(caller: &Caller<'_, Host>, p: i32, n: i32) -> Result<Vec<u8>, wasmi::Error> {
    let mut out = vec![0; n as usize];
    memory(caller)?
        .read(caller, p as u32 as usize, &mut out)
        .map_err(|e| wasmi::Error::new(format!("bytes of the module's: {e}")))?;
    Ok(out)
}

/// The string at `p`, `n` bytes long.
fn text(caller: &Caller<'_, Host>, p: i32, n: i32) -> Result<String, wasmi::Error> {
    Ok(String::from_utf8_lossy(&bytes(caller, p, n)?).into_owned())
}

/// `bytes` put in the calling module's memory, through its `cabi_realloc`.
fn give(c: &mut Caller<'_, Host>, bytes: &[u8], align: i32) -> Result<i32, wasmi::Error> {
    let realloc = c
        .get_export("cabi_realloc")
        .and_then(Extern::into_func)
        .ok_or_else(|| wasmi::Error::new("the module exports no `cabi_realloc`"))?
        .typed::<(i32, i32, i32, i32), i32>(&*c)?;
    let p = realloc.call(&mut *c, (0, 0, align, (bytes.len() as i32).max(1)))?;
    memory(c)?
        .write(&mut *c, p as u32 as usize, bytes)
        .map_err(|e| wasmi::Error::new(format!("bytes into the module's memory: {e}")))?;
    Ok(p)
}

/// A refused call: it traps its caller.
fn refused(why: String) -> wasmi::Error {
    wasmi::Error::new(why)
}

/// `mods.call`: routed to the mod that serves it, whose `serve` runs inside.
fn call(
    c: &mut Caller<'_, Host>,
    (unit, function, handle): (i64, i64, i64),
    (p, n): (i32, i32),
    ret: i32,
) -> Result<(), wasmi::Error> {
    let routed = c
        .data()
        .router
        .route(unit as u64, function as u64, handle as u64)
        .map_err(refused)?;
    let args = bytes(c, p, n)?;
    serve_routed(c, &routed, handle, &args, ret)
}

/// `mods.call-struct`: a call through a trait value whose struct is another mod's,
/// routed by the struct's key to the mod that serves it, or to its trait's default
/// for a value, served about no carrier.
fn call_struct(
    c: &mut Caller<'_, Host>,
    (kp, kn): (i32, i32),
    function: i64,
    (p, n): (i32, i32),
    ret: i32,
) -> Result<(), wasmi::Error> {
    let key = text(c, kp, kn)?;
    let args = bytes(c, p, n)?;
    let routed = c
        .data()
        .router
        .route_struct(&key, function as u64, &args)
        .map_err(refused)?;
    serve_routed(c, &routed, 0, &args, ret)
}

/// A routed call served by its mod's `serve` about `handle`, `args` the call's
/// bytes; the answer written to the caller's return area at `ret`.
fn serve_routed(
    c: &mut Caller<'_, Host>,
    routed: &Routed,
    handle: i64,
    args: &[u8],
    ret: i32,
) -> Result<(), wasmi::Error> {
    // A default of the caller's own: it runs it itself.
    if routed.not_served {
        // `err` (case 1) of no bytes.
        let mut area = [0u8; 12];
        area[0] = 1;
        area[4..8].copy_from_slice(&give(c, &[], 1)?.to_le_bytes());
        return memory(c)?
            .write(&mut *c, ret as u32 as usize, &area)
            .map_err(|e| refused(format!("`call`'s return area: {e}")));
    }
    let args = routed.args(args);
    let n = args.len() as i32;
    let (unit, function) = (routed.unit as i64, routed.function as i64);
    let target = routed.module;
    let spare = c
        .data_mut()
        .router
        .enter_routed(routed, handle as u64)
        .map_err(refused)?;
    let t = match spare {
        0 => {
            states::keep_entered(&mut *c, target).map_err(refused)?;
            c.data().mods[target].clone()
        }
        n => spare_instance(c, target, n).map_err(refused)?,
    };
    let kept = (spare > 0).then(|| c.data().kept_aside());
    let serve = t
        .serve
        .ok_or_else(|| refused("the mod serves no calls".into()))?;
    let at = t.realloc.call(&mut *c, (0, 0, 1, n.max(1)))?;
    t.memory
        .write(&mut *c, at as u32 as usize, &args)
        .map_err(|e| refused(format!("the call's bytes: {e}")))?;
    let area = serve.call(&mut *c, (unit, function, handle, at, n))?;
    if let Some(kept) = kept {
        c.data_mut().put_aside_back(kept);
    }
    c.data_mut().router.leave();
    let mut words = [0u8; 12];
    t.memory
        .read(&*c, area as u32 as usize, &mut words)
        .map_err(|e| refused(format!("`serve`'s return area: {e}")))?;
    let word =
        |at: usize| u32::from_le_bytes([words[at], words[at + 1], words[at + 2], words[at + 3]]);
    let mut answer = vec![0; word(8) as usize];
    t.memory
        .read(&*c, word(4) as usize, &mut answer)
        .map_err(|e| refused(format!("`serve`'s answer: {e}")))?;
    let q = give(c, &answer, 1)?;
    let mut area = [0u8; 12];
    area[0] = words[0];
    area[4..8].copy_from_slice(&q.to_le_bytes());
    area[8..12].copy_from_slice(&(answer.len() as u32).to_le_bytes());
    memory(c)?
        .write(&mut *c, ret as u32 as usize, &area)
        .map_err(|e| refused(format!("`call`'s return area: {e}")))
}

/// Mod `m`'s `n`th spare instance, made when it is first needed.
fn spare_instance(c: &mut Caller<'_, Host>, m: usize, n: usize) -> Result<Exports, String> {
    while c.data().spares[m].len() < n {
        let (engine, module) = (c.engine().clone(), c.data().modules[m].clone());
        let made = instance_of(&engine, &module, m, &mut *c)?;
        c.data_mut().spares[m].push(made);
    }
    Ok(c.data().spares[m][n - 1].clone())
}

impl Host {
    /// What a run on a spare instance could write of its mod's: the store, the mods'
    /// wakes, and what they listen for.
    fn kept_aside(&self) -> Aside {
        (
            self.store.clone(),
            self.wakes.clone(),
            self.listening.clone(),
        )
    }

    /// Nothing a run on a spare instance saved is kept.
    fn put_aside_back(&mut self, (store, wakes, listening): Aside) {
        self.store = store;
        self.wakes = wakes;
        self.listening = listening;
    }
}

/// [`Host::kept_aside`]'s.
type Aside = (crate::run::store::Store, Vec<i64>, Vec<Vec<u64>>);

/// `mods.things`: every unit that offers the trait, on the toy's one carrier
/// (handle 0); none on another handle.
fn things(
    c: &mut Caller<'_, Host>,
    find: i64,
    one: i32,
    on: i64,
    ret: i32,
) -> Result<(), wasmi::Error> {
    let offers = match one != 0 && on != 0 {
        true => Vec::new(),
        false => c.data().router.offers(find as u64),
    };
    let mut rows = Vec::new();
    for (_, unit) in &offers {
        rows.extend(0u64.to_le_bytes());
        rows.extend(unit.to_le_bytes());
    }
    let p = give(c, &rows, 8)?;
    let mut area = [0u8; 8];
    area[..4].copy_from_slice(&p.to_le_bytes());
    area[4..].copy_from_slice(&(offers.len() as u32).to_le_bytes());
    memory(c)?
        .write(&mut *c, ret as u32 as usize, &area)
        .map_err(|e| refused(format!("`things`' return area: {e}")))
}

/// `handles` in the calling module's memory as a `list<u64>`, its place and length
/// written to the return area at `ret`.
fn give_handles(c: &mut Caller<'_, Host>, handles: &[u64], ret: i32) -> Result<(), wasmi::Error> {
    let bytes: Vec<u8> = handles.iter().flat_map(|h| h.to_le_bytes()).collect();
    let p = give(c, &bytes, 8)?;
    let mut area = [0u8; 8];
    area[..4].copy_from_slice(&p.to_le_bytes());
    area[4..].copy_from_slice(&(handles.len() as u32).to_le_bytes());
    memory(c)?
        .write(&mut *c, ret as u32 as usize, &area)
        .map_err(|e| refused(format!("a list's return area: {e}")))
}

/// `option<u32>` in the return area at `ret`: its case's byte, then the value at
/// four.
fn give_option(c: &mut Caller<'_, Host>, v: Option<u32>, ret: i32) -> Result<(), wasmi::Error> {
    let mut area = [0u8; 8];
    if let Some(v) = v {
        area[0] = 1;
        area[4..].copy_from_slice(&v.to_le_bytes());
    }
    memory(c)?
        .write(&mut *c, ret as u32 as usize, &area)
        .map_err(|e| refused(format!("an option's return area: {e}")))
}

/// The name the toy keeps mod `i`'s `cell` under: a cell of the ledger's, or a
/// `saved` var's key of the store's.
fn cell(c: &Caller<'_, Host>, i: usize, p: i32, n: i32) -> Result<String, wasmi::Error> {
    Ok(Ledger::cell(&c.data().prefixes[i], &text(c, p, n)?))
}

/// What the ledger refuses traps the run, saying why.
fn answered<T>(
    c: &mut Caller<'_, Host>,
    r: Result<T, super::ledger::Refused>,
) -> Result<T, wasmi::Error> {
    r.map_err(|e| {
        c.data_mut().fault = Some(e.to_string());
        refused(e.to_string())
    })
}

/// The toy's transactions' and ledger's imports for mod `i` ([`super::ledger`]).
fn link_ledger(linker: &mut Linker<Host>, i: usize) -> Result<(), wasmi::errors::LinkerError> {
    linker.func_wrap(TRANSACTIONS, "begin", |mut c: Caller<'_, Host>| {
        let h = c.data_mut();
        h.ledger.begin();
        h.entered.begin(h.outbox.len());
    })?;
    linker.func_wrap(
        TRANSACTIONS,
        "end",
        |mut c: Caller<'_, Host>, keep: i32| -> Result<i32, wasmi::Error> {
            let kept = c.data_mut().ledger.end(keep != 0);
            if let Some(undo) = c.data_mut().entered.end(keep != 0 && kept) {
                states::put_back(&mut c, undo).map_err(refused)?;
            }
            Ok(i32::from(kept))
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "mint",
        |mut c: Caller<'_, Host>, _kind: i32, _kn: i32, count: i64, _reason: i32, _rn: i32| {
            c.data_mut().ledger.mint(count) as i32
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "take",
        move |mut c: Caller<'_, Host>, _handle: i64, p: i32, n: i32, count: i64, ret: i32| {
            let key = cell(&c, i, p, n)?;
            let held = c.data_mut().ledger.take(&key, count);
            give_option(&mut c, held, ret)
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "put",
        move |mut c: Caller<'_, Host>, _handle: i64, p: i32, n: i32, held: i32| {
            let key = cell(&c, i, p, n)?;
            let r = c.data_mut().ledger.put(&key, held as u32);
            answered(&mut c, r)
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "value",
        move |c: Caller<'_, Host>, _handle: i64, p: i32, n: i32| {
            let key = cell(&c, i, p, n)?;
            Ok(c.data().ledger.value(&key))
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "split",
        |mut c: Caller<'_, Host>, held: i32, count: i64, ret: i32| {
            let r = c.data_mut().ledger.split(held as u32, count);
            let part = answered(&mut c, r)?;
            give_option(&mut c, part, ret)
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "merge",
        |mut c: Caller<'_, Host>, into: i32, other: i32| {
            let r = c.data_mut().ledger.merge(into as u32, other as u32);
            answered(&mut c, r)
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "burn",
        |mut c: Caller<'_, Host>, held: i32, _reason: i32, _n: i32| {
            let r = c.data_mut().ledger.burn(held as u32);
            answered(&mut c, r)
        },
    )?;
    linker.func_wrap(
        LEDGER,
        "held-value",
        |mut c: Caller<'_, Host>, held: i32| {
            let r = c.data().ledger.held_value(held as u32);
            answered(&mut c, r)
        },
    )?;
    Ok(())
}

/// The toy's imports for mod `i`.
fn linker(engine: &Engine, i: usize) -> Result<Linker<Host>, String> {
    let mut linker = <Linker<Host>>::new(engine);
    let wrap = |e: wasmi::errors::LinkerError| format!("linking: {e}");
    link_ledger(&mut linker, i).map_err(wrap)?;
    linker
        .func_wrap(
            CONSOLE,
            "print",
            |mut c: Caller<'_, Host>, p: i32, n: i32| {
                let line = text(&c, p, n)?;
                c.data_mut().lines.push(line);
                Ok(())
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            CONSOLE,
            "fault",
            |mut c: Caller<'_, Host>, known: i32, site: i32, p: i32, n: i32| {
                let why = text(&c, p, n)?;
                let h = c.data_mut();
                let m = h.router.innermost().map_or(0, |(m, _)| m);
                let site = (known != 0).then_some(site as u32);
                let said = h.sites.get(m).map_or(why.clone(), |s| s.say(site, &why));
                h.fault = Some(h.router.said_by(m, said));
                Ok(())
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            STORE,
            "get",
            |mut c: Caller<'_, Host>, p: i32, n: i32, ret: i32| {
                let key = text(&c, p, n)?;
                let v = super::store::get(&c.data().store, &key);
                let mut area = [0u8; 16];
                if let Some(v) = v {
                    area[0] = 1;
                    area[8..].copy_from_slice(&v.to_le_bytes());
                }
                memory(&c)?
                    .write(&mut c, ret as u32 as usize, &area)
                    .map_err(|e| wasmi::Error::new(format!("a return area: {e}")))
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            STORE,
            "set",
            |mut c: Caller<'_, Host>, p: i32, n: i32, v: i64| {
                let key = text(&c, p, n)?;
                super::store::set(&mut c.data_mut().store, &key, v);
                Ok(())
            },
        )
        .map_err(wrap)?;
    // A `saved` var's value: an `option<list<u8>>` through a return area, its case's
    // byte, then the list's place and length at four.
    linker
        .func_wrap(
            STORE,
            "load",
            move |mut c: Caller<'_, Host>, p: i32, n: i32, ret: i32| {
                let key = cell(&c, i, p, n)?;
                let mut area = [0u8; 12];
                if let Some(bytes) = super::store::load(&c.data().store, &key) {
                    let at = give(&mut c, &bytes, 1)?;
                    area[0] = 1;
                    area[4..8].copy_from_slice(&at.to_le_bytes());
                    area[8..].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
                }
                memory(&c)?
                    .write(&mut c, ret as u32 as usize, &area)
                    .map_err(|e| wasmi::Error::new(format!("a return area: {e}")))
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            STORE,
            "save",
            move |mut c: Caller<'_, Host>, p: i32, n: i32, vp: i32, vn: i32| {
                let key = cell(&c, i, p, n)?;
                let value = bytes(&c, vp, vn)?;
                super::store::save(&mut c.data_mut().store, &key, value);
                Ok(())
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            STORE,
            "spend",
            |mut c: Caller<'_, Host>, p: i32, n: i32, count: i64, ret: i32| {
                let key = text(&c, p, n)?;
                let mut area = [0u8; 16];
                match super::stage::spend(&mut c.data_mut().store, &key, count) {
                    Ok(left) => area[8..].copy_from_slice(&left.to_le_bytes()),
                    Err(why) => {
                        let at = give(&mut c, why.as_bytes(), 1)?;
                        area[0] = 1;
                        area[8..12].copy_from_slice(&at.to_le_bytes());
                        area[12..].copy_from_slice(&(why.len() as i32).to_le_bytes());
                    }
                }
                memory(&c)?
                    .write(&mut c, ret as u32 as usize, &area)
                    .map_err(|e| wasmi::Error::new(format!("a return area: {e}")))
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(CLOCK, "now", |c: Caller<'_, Host>| c.data().now)
        .map_err(wrap)?;
    linker
        .func_wrap(TASKS, "wake", move |mut c: Caller<'_, Host>, at: i64| {
            c.data_mut().wakes[i] = at;
        })
        .map_err(wrap)?;
    linker
        .func_wrap(
            TASKS,
            "send",
            |mut c: Caller<'_, Host>, key: i64, p: i32, n: i32| {
                let payload = bytes(&c, p, n)?;
                let key = key as u64;
                c.data_mut().outbox.send(Sent::Answer { key, payload });
                Ok(())
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            TASKS,
            "listen",
            move |mut c: Caller<'_, Host>, p: i32, n: i32| {
                let keys = bytes(&c, p, n * 8)?;
                let keys = keys
                    .chunks_exact(8)
                    .map(|k| u64::from_le_bytes(k.try_into().expect("eight bytes")))
                    .collect();
                c.data_mut().listening[i] = keys;
                Ok(())
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            RANDOM,
            "draw",
            |mut c: Caller<'_, Host>, site: i64, _subject: i64, low: i64, high: i64| {
                c.data_mut().dice.draw(site as u64, low, high)
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            FIND,
            "all",
            |mut c: Caller<'_, Host>, _p: i32, _n: i32, ret: i32| {
                give_handles(&mut c, &super::stage::all(), ret)
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            FIND,
            "near",
            |mut c: Caller<'_, Host>,
             _p: i32,
             _n: i32,
             x: f64,
             y: f64,
             z: f64,
             within: f64,
             ret: i32| {
                give_handles(&mut c, &super::stage::near([x, y, z], within), ret)
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            MODS,
            "call",
            |mut c: Caller<'_, Host>,
             unit: i64,
             function: i64,
             handle: i64,
             p: i32,
             n: i32,
             ret: i32| { call(&mut c, (unit, function, handle), (p, n), ret) },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            MODS,
            "call-struct",
            |mut c: Caller<'_, Host>, kp: i32, kn: i32, function: i64, p: i32, n: i32, ret: i32| {
                call_struct(&mut c, (kp, kn), function, (p, n), ret)
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            MODS,
            "raise",
            move |mut c: Caller<'_, Host>, event: i64, handle: i64, p: i32, n: i32| {
                let payload = bytes(&c, p, n)?;
                c.data_mut().outbox.send(Sent::Raised {
                    from: i,
                    event: event as u64,
                    handle: handle as u64,
                    payload,
                });
                Ok(())
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(MODS, "loaded", |c: Caller<'_, Host>, p: i32, n: i32| {
            let name = text(&c, p, n)?;
            Ok(i32::from(c.data().router.loaded(&name)))
        })
        .map_err(wrap)?;
    linker
        .func_wrap(
            MODS,
            "things",
            |mut c: Caller<'_, Host>, find: i64, one: i32, on: i64, ret: i32| {
                things(&mut c, find, one, on, ret)
            },
        )
        .map_err(wrap)?;
    linker
        .func_wrap(
            MODS,
            "things-near",
            |mut c: Caller<'_, Host>, find: i64, x: f64, y: f64, z: f64, within: f64, ret: i32| {
                // Every carrier stands on the toy's one spot: all of them, or none.
                let here = !super::stage::near([x, y, z], within).is_empty();
                things(&mut c, find, i32::from(!here), i64::from(!here), ret)
            },
        )
        .map_err(wrap)?;
    Ok(linker)
}

/// The most a run may do before it is stopped as one that never ends, in wasmi's fuel
/// (about one for each instruction): a few seconds of work.
const FUEL: u64 = 2_000_000_000;

/// The engine a project runs in: each run's work is counted ([`FUEL`]), and calls nest
/// ten times deeper than wasmi's own limit of 1,000, which a function that walks a list
/// by calling itself reaches.
fn engine() -> Engine {
    let mut c = wasmi::Config::default();
    c.consume_fuel(true);
    c.set_max_recursion_depth(10_000);
    c.set_max_stack_height(16 << 20);
    Engine::new(&c)
}

/// Why a run stopped when its module said nothing: `e`, and how many bytes of memory the
/// module had then. `None` when `e` says no more than that it stopped.
fn unsaid(e: &wasmi::Error, memory: usize) -> Option<String> {
    use wasmi::TrapCode as T;
    let why = match e.as_trap_code() {
        Some(T::StackOverflow) => super::TOO_DEEP,
        Some(T::OutOfFuel) => super::TOO_LONG,
        // The allocator traps when no more memory is to be had, which is at 2 GiB.
        Some(T::UnreachableCodeReached | T::MemoryOutOfBounds) if memory >= super::LOTS => {
            super::TOO_BIG
        }
        Some(_) => return None,
        None => return Some(e.to_string()),
    };
    Some(why.to_string())
}

/// Each of `cores` instantiated in a fresh store holding `host`.
fn instantiate(engine: &Engine, cores: &[Vec<u8>], host: Host) -> Result<Store<Host>, String> {
    let mut st = Store::new(engine, host);
    // What the host itself asks of a module (its memory, its state) is no run, and is
    // not counted.
    st.set_fuel(u64::MAX).map_err(|e| e.to_string())?;
    for (i, core) in cores.iter().enumerate() {
        let module =
            Module::new(engine, core).map_err(|e| format!("wasmi refuses the module: {e}"))?;
        let exports = instance_of(engine, &module, i, &mut st)?;
        let h = st.data_mut();
        h.mods.push(exports);
        h.modules.push(module);
        h.spares.push(Vec::new());
    }
    Ok(st)
}

/// An instance of mod `i`'s `module` in the store `st`.
fn instance_of(
    engine: &Engine,
    module: &Module,
    i: usize,
    mut st: impl wasmi::AsContextMut<Data = Host>,
) -> Result<Exports, String> {
    let instance = linker(engine, i)?
        .instantiate_and_start(&mut st, module)
        .map_err(|e| format!("instantiating: {e}"))?;
    let memory = instance
        .get_memory(&st, "memory")
        .ok_or("the module exports no memory")?;
    let export = |name: &str| {
        instance
            .get_func(&st, name)
            .ok_or_else(|| format!("the module exports no `{name}`"))
    };
    let typed = |e: wasmi::Error| format!("an export's type: {e}");
    let serve = match instance.get_func(&st, "serve") {
        Some(f) => Some(f.typed(&st).map_err(typed)?),
        None => None,
    };
    Ok(Exports {
        memory,
        run: export("run")?.typed(&st).map_err(typed)?,
        resume: export("resume")?.typed(&st).map_err(typed)?,
        fire: export("fire")?.typed(&st).map_err(typed)?,
        hear: export("hear")?.typed(&st).map_err(typed)?,
        deliver: export("deliver")?.typed(&st).map_err(typed)?,
        serve,
        save_state: export("save-state")?.typed(&st).map_err(typed)?,
        load_state: export("load-state")?.typed(&st).map_err(typed)?,
        realloc: export("cabi_realloc")?.typed(&st).map_err(typed)?,
    })
}

impl Wasm {
    /// Instantiate core module `core`, a mod alone whose build gave call table
    /// `table`, with the store as `store` holds it. The mod is registered with the
    /// router as any mod is, so `mods.things` lists its own units.
    pub fn new(
        core: &[u8],
        table: CallTable,
        store: crate::run::store::Store,
    ) -> Result<Wasm, String> {
        let router = Router::alone("", table)?;
        Wasm::together(&[(String::new(), core.to_vec())], router, store)
    }

    /// Several mods' core modules (each with its id), instantiated in one store
    /// with the store as `store` holds it, their calls routed by `router`, where
    /// each is registered in this order.
    pub fn together(
        mods: &[(String, Vec<u8>)],
        router: Router,
        store: crate::run::store::Store,
    ) -> Result<Wasm, String> {
        let engine = engine();
        let cores: Vec<Vec<u8>> = mods.iter().map(|(_, c)| c.clone()).collect();
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites: cores.iter().map(|c| SiteTable::of(c)).collect(),
            store,
            now: 0,
            wakes: vec![-1; mods.len()],
            router,
            mods: Vec::new(),
            modules: Vec::new(),
            spares: Vec::new(),
            dice: super::stage::Dice::default(),
            ledger: Ledger::default(),
            prefixes: mods.iter().map(|(id, _)| id.clone()).collect(),
            outbox: Outbox::default(),
            listening: vec![Vec::new(); mods.len()],
            entered: Entered::default(),
        };
        Ok(Wasm {
            store: instantiate(&engine, &cores, host)?,
            engine,
            cores,
            ids: mods.iter().map(|(id, _)| id.clone()).collect(),
            next: Vec::new(),
        })
    }

    /// The first of `cores` (a program's versions' modules, each with its call
    /// table) instantiated, with the store as `store` holds it; each swap takes up
    /// the next.
    pub fn versions(
        cores: &[(Vec<u8>, CallTable)],
        store: crate::run::store::Store,
    ) -> Result<Wasm, String> {
        let ((core, table), rest) = cores.split_first().ok_or("a program of no versions")?;
        let mut w = Wasm::new(core, table.clone(), store)?;
        w.next = rest.to_vec();
        Ok(w)
    }

    /// The next version taken up: its module in place of the mod's, with its state
    /// carried when `carry` says so, and its call table registered.
    fn take_up(&mut self, carry: bool) -> Result<(), String> {
        let (core, table) = self.next.remove(0);
        self.take_over(vec![core], carry)?;
        self.store.data_mut().router = Router::alone("", table)?;
        Ok(())
    }

    /// Mod `m`'s export `f`, called as a run of the mod's, then what the runs sent
    /// handed on ([`Wasm::hand_on`]).
    fn in_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<T, wasmi::Error>,
    ) -> Result<T, Stop> {
        let v = self.one_run(m, f)?;
        self.hand_on()?;
        Ok(v)
    }

    /// Mod `m`'s export `f`, called as a run of the mod's: the router told it runs.
    /// A run that traps keeps nothing: its transaction undone, what it sent dropped.
    fn one_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<T, wasmi::Error>,
    ) -> Result<T, Stop> {
        let e = self.store.data().mods[m].clone();
        let (printed, sent) = (
            self.store.data().lines.len(),
            self.store.data().outbox.len(),
        );
        let router = &mut self.store.data_mut().router;
        router.clear();
        router.enter(m, 0).map_err(Stop::Broken)?;
        let fuel =
            |st: &mut Store<Host>, n| (st.set_fuel(n)).map_err(|e| Stop::Broken(e.to_string()));
        fuel(&mut self.store, FUEL)?;
        let r = f(&mut self.store, &e);
        fuel(&mut self.store, u64::MAX)?;
        if let Err(e) = &r
            && self.store.data().fault.is_none()
        {
            let mods = self.store.data().mods.clone();
            let most = (mods.iter())
                .map(|x| x.memory.data_size(&self.store))
                .max()
                .unwrap_or(0);
            self.store.data_mut().fault = unsaid(e, most);
        }
        self.store.data_mut().router.clear();
        if r.is_err() {
            self.store.data_mut().ledger.abort();
            if let Some(undo) = self.store.data_mut().entered.abort() {
                states::put_back(&mut self.store, undo).map_err(Stop::Broken)?;
            }
            let h = self.store.data_mut();
            h.outbox.truncate(sent);
            crate::run::mark_undone(&mut h.lines[printed..]);
        }
        r.map_err(|_| Stop::Fault)
    }

    /// Everything the runs sent, handed on in order, each delivery a run of its
    /// own whose sends join the queue: an event to the `hear` of each handler that
    /// hears it, an answer to the `deliver` of every mod that listens for its key.
    /// One that faults undoes itself alone, and the rest is still handed on.
    fn hand_on(&mut self) -> Result<(), Stop> {
        while let Some(sent) = self.store.data_mut().outbox.take_next() {
            match sent {
                Sent::Raised {
                    from,
                    event,
                    handle,
                    payload,
                } => {
                    for h in self.store.data().router.hearers(from, event) {
                        let (p, n) = self.put(h.module, &payload).map_err(Stop::Broken)?;
                        let r = self.one_run(h.module, |st, e| {
                            (e.hear).call(st, (h.handler as i64, handle as i64, p, n))
                        });
                        self.delivered(&h.by, r)?;
                    }
                }
                Sent::Answer { key, payload } => {
                    for m in 0..self.cores.len() {
                        if !self.store.data().listening[m].contains(&key) {
                            continue;
                        }
                        let (p, n) = self.put(m, &payload).map_err(Stop::Broken)?;
                        let r = self.one_run(m, |st, e| e.deliver.call(st, (key as i64, p, n)));
                        self.delivered("a waiting call's answer", r)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A delivery to `by` ended: a fault kept beside the others'.
    fn delivered(&mut self, by: &str, r: Result<(), Stop>) -> Result<(), Stop> {
        if r == Err(Stop::Fault) {
            let h = self.store.data_mut();
            let why = h.fault.take();
            h.outbox.faulted(by, why);
            return Ok(());
        }
        r
    }

    /// `bytes` in mod `m`'s memory ([`states::put`]).
    fn put(&mut self, m: usize, bytes: &[u8]) -> Result<(i32, i32), String> {
        states::put(&mut self.store, m, bytes)
    }

    /// Every mod's state saved, `cores` instantiated afresh in a new store, and the
    /// states loaded there.
    fn take_over(&mut self, cores: Vec<Vec<u8>>, carry: bool) -> Result<(), String> {
        let saved = match carry {
            true => (0..self.cores.len())
                .map(|m| states::save(&mut self.store, m))
                .collect::<Result<Vec<_>, _>>()?,
            false => Vec::new(),
        };
        let old = self.store.data();
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites: cores.iter().map(|c| SiteTable::of(c)).collect(),
            store: old.store.clone(),
            now: old.now,
            wakes: vec![-1; cores.len()],
            router: old.router.clone(),
            mods: Vec::new(),
            modules: Vec::new(),
            spares: Vec::new(),
            dice: old.dice.clone(),
            ledger: old.ledger.clone(),
            prefixes: old.prefixes.clone(),
            outbox: Outbox::default(),
            listening: vec![Vec::new(); cores.len()],
            entered: Entered::default(),
        };
        self.store = instantiate(&self.engine, &cores, host)?;
        self.cores = cores;
        for (m, state) in saved.iter().enumerate() {
            states::load(&mut self.store, m, state)?;
        }
        Ok(())
    }

    /// The mod a body's name is of, and the name within it.
    fn entry<'e>(&self, entry: &'e str) -> Result<(usize, &'e str), Stop> {
        if self.ids.len() == 1 && self.ids[0].is_empty() {
            return Ok((0, entry));
        }
        let (m, rest) = crate::mods::split_entry(entry)
            .ok_or_else(|| Stop::Broken(format!("`{entry}` names no mod")))?;
        let i = self
            .ids
            .iter()
            .position(|id| id == m)
            .ok_or_else(|| Stop::Broken(format!("no mod `{m}` is loaded")))?;
        Ok((i, rest))
    }

    /// How many bytes the first module's memory has: what a long run must keep
    /// bounded.
    pub fn memory_bytes(&self) -> usize {
        self.store.data().mods[0].memory.data_size(&self.store)
    }
}

impl Tier for Wasm {
    fn set_now(&mut self, tick: i64) {
        self.store.data_mut().now = tick;
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        // The name goes into the module's memory as the canonical ABI passes a
        // string: allocated there, then its bytes and their count.
        let (m, name) = self.entry(entry)?;
        let (p, n) = self.put(m, name.as_bytes()).map_err(Stop::Broken)?;
        self.in_run(m, |st, e| e.run.call(st, (p, n)))
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        for m in 0..self.cores.len() {
            if (0..=now).contains(&self.store.data().wakes[m]) {
                self.in_run(m, |st, e| e.resume.call(st, now))?;
            }
        }
        Ok(())
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        for m in 0..self.cores.len() {
            let (ev, en) = self.put(m, event.as_bytes()).map_err(Stop::Broken)?;
            let (p, pn) = self.put(m, payload).map_err(Stop::Broken)?;
            self.in_run(m, |st, e| e.fire.call(st, (ev, en, p, pn)))?;
        }
        Ok(())
    }

    fn wake(&self) -> i64 {
        let wakes = &self.store.data().wakes;
        wakes
            .iter()
            .copied()
            .filter(|w| *w >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        self.take_over(self.cores.clone(), true)
    }

    fn swap(&mut self, moves: &[patina_link::carry::CellMove]) -> Result<(), String> {
        if self.next.is_empty() || self.cores.len() != 1 {
            return Err("a swap with no next version".into());
        }
        let h = self.store.data_mut();
        let prefix = h.prefixes.first().cloned().unwrap_or_default();
        for m in moves {
            let cell = |c: &str| Ledger::cell(&prefix, c);
            h.ledger.rename(&cell(&m.from), &cell(&m.to));
        }
        self.take_up(true)
    }

    fn decline(&mut self) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a swap with no next version".into());
        }
        self.next.remove(0);
        Ok(())
    }

    fn release(&mut self) -> Result<(), String> {
        if self.next.is_empty() || self.cores.len() != 1 {
            return Err("a release with no next version".into());
        }
        self.take_up(false)
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.store.data_mut().lines)
    }

    fn take_fault(&mut self) -> Option<String> {
        self.store.data_mut().fault.take()
    }

    fn take_faulted(&mut self) -> Vec<String> {
        self.store.data_mut().outbox.take_faults()
    }

    fn store(&self) -> crate::run::store::Store {
        self.store.data().store.clone()
    }

    fn ledger(&self) -> BTreeMap<String, i64> {
        self.store.data().ledger.cells()
    }
}

#[cfg(test)]
#[path = "../../tests/src/run/wasm_test.rs"]
mod tests;
