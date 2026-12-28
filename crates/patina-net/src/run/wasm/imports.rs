//! The net host's imports, answered from the WIT's core signatures alone: a
//! `list<_>`, `option<list<u8>>` or `result<list<u8>, list<u8>>` comes back through
//! a return area ([`give_case`], [`give_list`]).

use wasmi::{AsContextMut, Caller, Engine, Extern, Linker, Memory, Module, Store};

use super::{Exports, Host, POOL};
use patina_toy::run::outbox::Sent;

/// The interfaces of `net:host@0.1.0`, as the core module imports them.
const LOG: &str = "net:host/log@0.1.0";
const CLOCK: &str = "net:host/clock@0.1.0";
const NODE: &str = "net:host/node@0.1.0";
const BATCH: &str = "net:host/batch@0.1.0";
const INSTANCES: &str = "net:host/instances@0.1.0";
const TASKS: &str = "net:host/tasks@0.1.0";
const FIND: &str = "net:host/find@0.1.0";
const MODS: &str = "net:host/mods@0.1.0";
const TRANSACTIONS: &str = "net:host/transactions@0.1.0";

/// A refused call: it traps its caller.
fn refused(why: impl std::fmt::Display) -> wasmi::Error {
    wasmi::Error::new(why.to_string())
}

fn memory(c: &Caller<'_, Host>) -> Result<Memory, wasmi::Error> {
    c.get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| refused("the module exports no memory"))
}

/// The `n` bytes at `p` of the caller's memory.
fn bytes(c: &Caller<'_, Host>, p: i32, n: i32) -> Result<Vec<u8>, wasmi::Error> {
    let mut out = vec![0; n as usize];
    memory(c)?
        .read(c, p as u32 as usize, &mut out)
        .map_err(|e| refused(format!("bytes of the module's: {e}")))?;
    Ok(out)
}

/// The string at `p`, `n` bytes long.
fn text(c: &Caller<'_, Host>, p: i32, n: i32) -> Result<String, wasmi::Error> {
    Ok(String::from_utf8_lossy(&bytes(c, p, n)?).into_owned())
}

/// `bytes` put in instance `e`'s memory through its `cabi_realloc`: where they are,
/// and how many.
pub(super) fn put(
    mut ctx: impl AsContextMut<Data = Host>,
    e: &Exports,
    bytes: &[u8],
) -> Result<(i32, i32), wasmi::Error> {
    let n = bytes.len() as i32;
    let p = e.realloc.call(&mut ctx, (0, 0, 8, n.max(1)))?;
    e.memory
        .write(&mut ctx, p as u32 as usize, bytes)
        .map_err(|e| refused(format!("bytes into the module's memory: {e}")))?;
    Ok((p, n))
}

/// `bytes` put in the caller's memory through its `cabi_realloc`: where they are.
fn give(c: &mut Caller<'_, Host>, bytes: &[u8]) -> Result<i32, wasmi::Error> {
    let realloc = c
        .get_export("cabi_realloc")
        .and_then(Extern::into_func)
        .ok_or_else(|| refused("the module exports no `cabi_realloc`"))?
        .typed::<(i32, i32, i32, i32), i32>(&*c)?;
    let p = realloc.call(&mut *c, (0, 0, 8, (bytes.len() as i32).max(1)))?;
    memory(c)?
        .write(&mut *c, p as u32 as usize, bytes)
        .map_err(|e| refused(format!("bytes into the module's memory: {e}")))?;
    Ok(p)
}

/// `area` written at `ret` of the caller's memory.
fn write_area(c: &mut Caller<'_, Host>, ret: i32, area: &[u8]) -> Result<(), wasmi::Error> {
    memory(c)?
        .write(&mut *c, ret as u32 as usize, area)
        .map_err(|e| refused(format!("a return area: {e}")))
}

/// A `result` or `option` of a `list<u8>` at `ret`: its case's byte, then the
/// bytes' place at four and their length at eight.
fn give_case(
    c: &mut Caller<'_, Host>,
    case: u8,
    bytes: &[u8],
    ret: i32,
) -> Result<(), wasmi::Error> {
    let p = give(c, bytes)?;
    let mut area = [0u8; 12];
    area[0] = case;
    area[4..8].copy_from_slice(&p.to_le_bytes());
    area[8..].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    write_area(c, ret, &area)
}

/// A `list<u64>` of `items` at `ret`: its place, then how many.
fn give_list(c: &mut Caller<'_, Host>, items: &[u64], ret: i32) -> Result<(), wasmi::Error> {
    let bytes: Vec<u8> = items.iter().flat_map(|h| h.to_le_bytes()).collect();
    let p = give(c, &bytes)?;
    let mut area = [0u8; 8];
    area[..4].copy_from_slice(&p.to_le_bytes());
    area[4..].copy_from_slice(&(items.len() as u32).to_le_bytes());
    write_area(c, ret, &area)
}

/// A pool of `module`'s instances, made in `store` ([`POOL`] of them).
pub(super) fn pool(
    engine: &Engine,
    module: &Module,
    store: &mut Store<Host>,
) -> Result<Vec<Exports>, String> {
    let linker = linker(engine).map_err(|e| format!("linking: {e}"))?;
    let mut pool = Vec::new();
    for _ in 0..POOL {
        let instance = linker
            .instantiate_and_start(&mut *store, module)
            .map_err(|e| format!("instantiating: {e}"))?;
        let st = &*store;
        let typed = |e: wasmi::Error| format!("an export's type: {e}");
        let export = |name: &str| {
            instance
                .get_func(st, name)
                .ok_or_else(|| format!("the module exports no `{name}`"))
        };
        let exports = Exports {
            memory: instance
                .get_memory(st, "memory")
                .ok_or("the module exports no memory")?,
            run: export("run")?.typed(st).map_err(typed)?,
            resume: export("resume")?.typed(st).map_err(typed)?,
            deliver: match instance.get_func(st, "deliver") {
                Some(f) => Some(f.typed(st).map_err(typed)?),
                None => None,
            },
            hear: match instance.get_func(st, "hear") {
                Some(f) => Some(f.typed(st).map_err(typed)?),
                None => None,
            },
            upgrade: match instance.get_func(st, "upgrade") {
                Some(f) => Some(f.typed(st).map_err(typed)?),
                None => None,
            },
            serve: match instance.get_func(st, "serve") {
                Some(f) => Some(f.typed(st).map_err(typed)?),
                None => None,
            },
            realloc: export("cabi_realloc")?.typed(st).map_err(typed)?,
        };
        pool.push(exports);
    }
    Ok(pool)
}

/// `mods.call`: routed to the mod that serves it, whose `serve` runs inside the
/// call in its pool's instance for the call's depth.
fn call(
    c: &mut Caller<'_, Host>,
    (unit, function, handle): (i64, i64, i64),
    args: Vec<u8>,
    ret: i32,
) -> Result<(), wasmi::Error> {
    let h = c.data_mut();
    let routed = h
        .router
        .route(unit as u64, function as u64, handle as u64)
        .map_err(refused)?;
    // A default of the caller's own: it runs it itself.
    if routed.not_served {
        // `err` (case 1) of no bytes.
        return give_case(c, 1, &[], ret);
    }
    let args = routed.args(&args);
    let (unit, function) = (routed.unit as i64, routed.function as i64);
    let target = routed.module;
    h.router.enter(target, handle as u64).map_err(refused)?;
    let depth = h.router.depth();
    let t = (h.pools.get(target))
        .and_then(|pool| pool.get(depth - 1))
        .cloned()
        .ok_or_else(|| refused(format!("calls onto other nodes nest deeper than {POOL}")))?;
    let serve = t.serve.ok_or_else(|| refused("the mod serves no calls"))?;
    let (p, n) = put(&mut *c, &t, &args)?;
    let area = serve.call(&mut *c, (unit, function, handle, p, n))?;
    c.data_mut().router.leave();
    let mut words = [0u8; 12];
    t.memory
        .read(&*c, area as u32 as usize, &mut words)
        .map_err(|e| refused(format!("`serve`'s return area: {e}")))?;
    let word = |at: usize| u32::from_le_bytes(words[at..at + 4].try_into().expect("four bytes"));
    let mut answer = vec![0; word(8) as usize];
    t.memory
        .read(&*c, word(4) as usize, &mut answer)
        .map_err(|e| refused(format!("`serve`'s answer: {e}")))?;
    give_case(c, words[0], &answer, ret)
}

/// The net host's imports.
fn linker(engine: &Engine) -> Result<Linker<Host>, wasmi::errors::LinkerError> {
    let mut l = <Linker<Host>>::new(engine);
    l.func_wrap(LOG, "line", |mut c: Caller<'_, Host>, p: i32, n: i32| {
        let line = text(&c, p, n)?;
        c.data_mut().lines.push(line);
        Ok(())
    })?;
    l.func_wrap(
        LOG,
        "fault",
        |mut c: Caller<'_, Host>, known: i32, site: i32, p: i32, n: i32| {
            let why = text(&c, p, n)?;
            let h = c.data_mut();
            let site = (known != 0).then_some(site as u32);
            let said = h
                .sites
                .get(h.calling())
                .map_or(why.clone(), |s| s.say(site, &why));
            h.fault = Some(h.router.said_by(h.calling(), said));
            Ok(())
        },
    )?;
    l.func_wrap(CLOCK, "now", |c: Caller<'_, Host>| c.data().now)?;
    l.func_wrap(NODE, "glow", |_: Caller<'_, Host>, _node: i64, _to: f64| {})?;
    l.func_wrap(
        BATCH,
        "mint",
        |_: Caller<'_, Host>, count: i64, _p: i32, _n: i32| count,
    )?;
    l.func_wrap(
        INSTANCES,
        "load",
        |mut c: Caller<'_, Host>, p: i32, n: i32, handle: i64, ret: i32| {
            let unit = text(&c, p, n)?;
            let h = c.data();
            let carries = (h.nodes.iter()).any(|(n, us)| *n == handle as u64 && us.contains(&unit));
            let copy = h
                .copies
                .get(&(h.calling(), unit, handle as u64))
                .cloned()
                .unwrap_or_default();
            match carries {
                true => give_case(&mut c, 1, &copy, ret),
                false => give_case(&mut c, 0, &[], ret),
            }
        },
    )?;
    l.func_wrap(
        INSTANCES,
        "save",
        |mut c: Caller<'_, Host>, p: i32, n: i32, handle: i64, sp: i32, sn: i32| {
            let (unit, state) = (text(&c, p, n)?, bytes(&c, sp, sn)?);
            let h = c.data_mut();
            h.copies.insert((h.calling(), unit, handle as u64), state);
            Ok(())
        },
    )?;
    l.func_wrap(
        TASKS,
        "wake",
        |mut c: Caller<'_, Host>, handle: i64, at: i64| {
            let h = c.data_mut();
            h.wakes.insert((h.calling(), handle as u64), at);
        },
    )?;
    l.func_wrap(
        TASKS,
        "send",
        |mut c: Caller<'_, Host>, key: i64, p: i32, n: i32| {
            let payload = bytes(&c, p, n)?;
            let key = key as u64;
            c.data_mut().outbox.send(Sent::Answer { key, payload });
            Ok(())
        },
    )?;
    l.func_wrap(
        TASKS,
        "listen",
        |mut c: Caller<'_, Host>, handle: i64, p: i32, n: i32| {
            let keys = bytes(&c, p, n * 8)?;
            let keys = (keys.chunks_exact(8))
                .map(|k| u64::from_le_bytes(k.try_into().expect("eight bytes")))
                .collect();
            let h = c.data_mut();
            h.listening.insert((h.calling(), handle as u64), keys);
            Ok(())
        },
    )?;
    l.func_wrap(
        FIND,
        "all",
        |mut c: Caller<'_, Host>, p: i32, n: i32, ret: i32| {
            let unit = text(&c, p, n)?;
            let handles: Vec<u64> = (c.data().nodes.iter())
                .filter(|(_, us)| us.contains(&unit))
                .map(|(h, _)| *h)
                .collect();
            give_list(&mut c, &handles, ret)
        },
    )?;
    l.func_wrap(
        MODS,
        "call",
        |mut c: Caller<'_, Host>,
         unit: i64,
         function: i64,
         handle: i64,
         p: i32,
         n: i32,
         ret: i32| {
            let args = bytes(&c, p, n)?;
            call(&mut c, (unit, function, handle), args, ret)
        },
    )?;
    l.func_wrap(MODS, "loaded", |c: Caller<'_, Host>, p: i32, n: i32| {
        let name = text(&c, p, n)?;
        Ok(i32::from(c.data().router.loaded(&name)))
    })?;
    l.func_wrap(
        MODS,
        "raise",
        |mut c: Caller<'_, Host>, event: i64, handle: i64, p: i32, n: i32| {
            let payload = bytes(&c, p, n)?;
            let h = c.data_mut();
            h.outbox.send(Sent::Raised {
                from: h.calling(),
                event: event as u64,
                handle: handle as u64,
                payload,
            });
            Ok(())
        },
    )?;
    l.func_wrap(TRANSACTIONS, "begin", |mut c: Caller<'_, Host>| {
        let h = c.data_mut();
        let level = h.level();
        h.levels.push(level);
    })?;
    l.func_wrap(TRANSACTIONS, "end", |mut c: Caller<'_, Host>, keep: i32| {
        let h = c.data_mut();
        if let Some(level) = h.levels.pop()
            && keep == 0
        {
            h.put_back(level);
        }
        i32::from(keep != 0)
    })?;
    Ok(l)
}
