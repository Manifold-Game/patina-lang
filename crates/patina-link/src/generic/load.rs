//! Loading a generic host: its prelude checked, its guest world found, and every
//! host function the prelude declares matched with its WIT function.

use std::collections::BTreeMap;

use patina_backend::PreludeSource;
use patina_host::{BindingId, HostBundle};
use patina_sema::HostPrelude;
use patina_wasm::abi::Layouts;
use wit_parser::{Resolve, Type, TypeDefKind, WorldId};

use crate::abi::{self, CallPlan, shape::unalias};

/// What a generic host is, once loaded.
pub(super) struct Loaded {
    pub prelude: HostPrelude,
    pub resolve: Resolve,
    pub world: WorldId,
    pub entry: String,
    pub plans: BTreeMap<BindingId, CallPlan>,
    pub guest: super::guest::GuestCalls,
    pub instances: Option<super::keep::InstanceCalls>,
    pub tasks: Option<super::paused::TaskCalls>,
    /// The snapshot exports' names: the state given out, and taken back.
    pub snapshot: Option<(String, String)>,
    /// The export the host fires its events through (`guest.fire`).
    pub fire: Option<String>,
    /// How mods reach each other through the host (`guest.mods`).
    pub mods: super::calls::ModCalls,
    /// The host's seeded draw (`guest.random`).
    pub random: Option<patina_wasm::abi::CoreSig>,
    /// Where a run that faults says why (`guest.fault`).
    pub fault: Option<patina_wasm::abi::CoreSig>,
    /// How the host finds carriers (`guest.find`).
    pub find: super::find::FindCalls,
    /// The host's transactions (`guest.transactions`).
    pub transactions: Option<super::transactions::TransactionCalls>,
    /// The host's ledger (`guest.ledger`).
    pub ledger: Option<super::ledger::LedgerCalls>,
}

pub(super) fn load(bundle: &HostBundle, source: &PreludeSource) -> Result<Loaded, String> {
    let d = &bundle.description;
    let guest = d.guest.as_ref().ok_or(
        "host.json: the generic backend needs a `guest` section: the world a mod's \
         component targets and its entry export",
    )?;
    let (mut prelude, diags) = patina_sema::prelude::read(&source.text, &d.surface);
    let errors: Vec<String> = diags
        .iter()
        .filter(|x| x.is_error())
        .map(|x| format!("{}: {} {}", source.name, x.code, x.message))
        .collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let resolve = bundle.wit.resolve()?;
    let world = find_world(&resolve, &guest.world)?;
    check_entry(&resolve, world, &guest.entry, guest.instances.is_some())?;
    let layouts = Layouts::new(&resolve);
    let instances = match &guest.instances {
        None => None,
        Some(i) => {
            if guest.persist.is_some() {
                return Err("host.json: a host that keeps instances keeps every var \
                     (`guest.instances`), so it names no `guest.persist`"
                    .into());
            }
            let signals = (guest.tasks.as_ref()).is_some_and(|t| t.signals.is_some());
            if i.gone && !signals {
                return Err("host.json: `guest.instances.gone` sends its notice as an answer, so the host names `guest.tasks.signals`"
                    .into());
            }
            if let Some(up) = &i.upgrade {
                check_upgrade(&resolve, world, up)?;
            }
            Some(instance_calls(&resolve, &layouts, i, &d.contract_version)?)
        }
    };
    let mut plans = BTreeMap::new();
    // What code that computes only may call: what the host admits in `read` mode,
    // and what lowering computes itself.
    let mut reads = Vec::new();
    let cancel = guest.tasks.as_ref().and_then(|t| t.cancel.as_deref());
    for member in prelude.all_members() {
        let Some(target) = member.target.as_deref() else {
            continue;
        };
        // The member that cancels a task is the backend's own.
        if Some(target) == cancel {
            continue;
        }
        // What lowering computes itself, carried as nothing or as a value it knows.
        if prelude.surface.lowering.inline(target).is_some() {
            reads.push((member.id, true));
            continue;
        }
        let (kind, name) = target
            .split_once('.')
            .ok_or_else(|| format!("`{target}` names no member of a host type"))?;
        let m = d.member(kind, name)?;
        let (iface, func) = function_of(&m.function, &d.contract_version)?;
        let plan = abi::plan(
            &resolve,
            &layouts,
            &prelude,
            member,
            (&iface, &func),
            m.refuses,
        )
        .map_err(|e| format!("`{target}` (`{}`): {e}", m.function))?;
        plans.insert(member.id, plan);
        reads.push((member.id, m.call_modes.iter().any(|c| c == "read")));
    }
    for (id, r) in reads {
        prelude.set_reads(id, r);
    }
    let calls = super::guest::calls(
        guest,
        &prelude,
        &plans,
        (&resolve, &layouts, &d.contract_version),
    )?;
    let by_handle = instances.is_some();
    let tasks = match &guest.tasks {
        None => None,
        Some(t) => Some(super::tasks_load::task_calls(
            &resolve,
            world,
            &prelude,
            t,
            &d.contract_version,
            by_handle,
        )?),
    };
    let snapshot = match &guest.snapshot {
        None => None,
        Some(s) => {
            if by_handle {
                return Err(
                    "host.json: a host that keeps instances holds every unit's state \
                     already (`guest.instances`), so it names no `guest.snapshot`"
                        .into(),
                );
            }
            super::tasks_load::check_snapshot(&resolve, world, s)?;
            Some((s.save.clone(), s.load.clone()))
        }
    };
    let fire = super::tasks_load::check_fire(&resolve, world, guest, &prelude, by_handle)?;
    let mods = match &guest.mods {
        None => super::calls::ModCalls::default(),
        Some(g) => super::calls::mod_calls(&resolve, world, g, &d.contract_version)?,
    };
    let random = guest
        .random
        .as_deref()
        .map(|r| {
            super::members::import(
                &resolve,
                "random",
                r,
                super::RANDOM_SHAPE,
                &d.contract_version,
            )
        })
        .transpose()?;
    let fault = guest
        .fault
        .as_deref()
        .map(|f| {
            super::members::import(
                &resolve,
                "fault",
                f,
                super::FAULT_SHAPE,
                &d.contract_version,
            )
        })
        .transpose()?;
    let find = match &guest.find {
        None => super::find::FindCalls::default(),
        Some(f) => super::find::find_calls(&resolve, f, &d.contract_version)?,
    };
    let ledger = guest
        .ledger
        .as_deref()
        .map(|i| super::ledger::ledger_calls(&resolve, i, &d.contract_version))
        .transpose()?;
    let transactions = guest
        .transactions
        .as_deref()
        .map(|i| super::transactions::transaction_calls(&resolve, i, &d.contract_version))
        .transpose()?;
    if transactions.is_none() {
        need_transactions(ledger.is_some(), mods.call.is_some())?;
    }
    prelude.limits = super::limits(&super::Declared {
        calls: &calls,
        instances: instances.is_some(),
        releases: instances.as_ref().is_some_and(|i| i.upgrade.is_some()),
        tasks: tasks.is_some(),
        signals: tasks.as_ref().is_some_and(|t| t.signals.is_some()),
        mods: &mods,
        random: random.is_some(),
        find: &find,
        ledger: ledger.is_some(),
    });
    Ok(Loaded {
        prelude,
        resolve,
        world,
        entry: guest.entry.clone(),
        plans,
        guest: calls,
        instances,
        tasks,
        snapshot,
        fire,
        mods,
        random,
        fault,
        find,
        transactions,
        ledger,
    })
}

/// That a host which names no `guest.transactions` needs none: one with a ledger
/// (`ledger`) or that carries calls between mods (`calls`) does, since a run that
/// fails must undo its changes to the ledger, and to every mod it called into.
fn need_transactions(ledger: bool, calls: bool) -> Result<(), String> {
    let why = match (ledger, calls) {
        (true, _) => "`guest.ledger`: every run changes the ledger as a transaction",
        (_, true) => {
            "`guest.mods.call`: a call into another mod is part of the caller's \
             transaction, undone when the caller fails"
        }
        _ => return Ok(()),
    };
    Err(format!(
        "host.json: a host that names {why}, so it names `guest.transactions` too"
    ))
}

/// A member's `function` (`toy:host/store#get`) as its interface, with the host's
/// contract version when it has one (`toy:host/store@0.1.0`), and its function.
pub(super) fn function_of(function: &str, version: &str) -> Result<(String, String), String> {
    let (iface, func) = function
        .split_once('#')
        .ok_or_else(|| format!("`{function}` names no function"))?;
    let iface = if version.is_empty() {
        iface.to_string()
    } else {
        format!("{iface}@{version}")
    };
    Ok((iface, func.to_string()))
}

/// The world `name` (`toy:host/toy-guest`, its version after an `@` or not).
fn find_world(resolve: &Resolve, name: &str) -> Result<WorldId, String> {
    resolve
        .worlds
        .iter()
        .find(|(_, w)| {
            let Some(pkg) = w.package else { return false };
            let p = &resolve.packages[pkg].name;
            let bare = format!("{}:{}/{}", p.namespace, p.name, w.name);
            bare == name
                || p.version
                    .as_ref()
                    .is_some_and(|v| format!("{bare}@{v}") == name)
        })
        .map(|(id, _)| id)
        .ok_or_else(|| format!("the host's WIT has no world `{name}`"))
}

/// `guest.instances`' functions, each checked to be what its role needs.
fn instance_calls(
    resolve: &Resolve,
    layouts: &Layouts,
    i: &patina_host::description::GuestInstances,
    version: &str,
) -> Result<super::keep::InstanceCalls, String> {
    let (load_iface, load_fn) = function_of(&i.load, version)?;
    let (save_iface, save_fn) = function_of(&i.save, version)?;
    let load = patina_wasm::abi::function(resolve, &load_iface, &load_fn)?;
    let save = patina_wasm::abi::function(resolve, &save_iface, &save_fn)?;
    let bytes = |t: &Type| {
        matches!(abi::shape::def(resolve, t), Some(TypeDefKind::List(e))
            if unalias(resolve, e) == Type::U8)
    };
    let keyed = |ps: &[wit_parser::Param]| {
        ps.len() >= 2
            && unalias(resolve, &ps[0].ty) == Type::String
            && unalias(resolve, &ps[1].ty) == Type::U64
    };
    let gives_state = load
        .result
        .as_ref()
        .and_then(|t| match abi::shape::def(resolve, t) {
            Some(TypeDefKind::Option(inner)) => Some(*inner),
            _ => None,
        });
    let payload = match gives_state {
        Some(inner) if load.params.len() == 2 && keyed(&load.params) && bytes(&inner) => {
            layouts.payload_offset(wit_parser::Int::U8, [None, Some(&inner)])
        }
        _ => {
            return Err(format!(
                "host.json: `guest.instances.load` names `{}`, which must be \
                 `func(unit: string, handle: u64) -> option<list<u8>>`",
                i.load
            ));
        }
    };
    if !(save.params.len() == 3 && keyed(&save.params) && bytes(&save.params[2].ty))
        || save.result.is_some()
    {
        return Err(format!(
            "host.json: `guest.instances.save` names `{}`, which must be \
             `func(unit: string, handle: u64, state: list<u8>)`",
            i.save
        ));
    }
    Ok(super::keep::InstanceCalls {
        load: patina_wasm::abi::import_sig(resolve, &load_iface, &load_fn)?,
        save: patina_wasm::abi::import_sig(resolve, &save_iface, &save_fn)?,
        payload,
        gone: i.gone,
        upgrade: i.upgrade.clone(),
    })
}

/// That the world exports `upgrade` (`guest.instances.upgrade`) as
/// `func(handle: u64)`: the carrier whose copies an older release kept in, nothing
/// out.
fn check_upgrade(resolve: &Resolve, world: WorldId, upgrade: &str) -> Result<(), String> {
    let f = super::tasks_load::export(resolve, world, upgrade)?;
    let takes_handle = f.params.len() == 1 && unalias(resolve, &f.params[0].ty) == Type::U64;
    match takes_handle && f.result.is_none() {
        true => Ok(()),
        false => Err(format!(
            "host.json: `guest.instances.upgrade` names `{upgrade}`, which must be              `func(handle: u64)`: the carrier whose copies an older release kept"
        )),
    }
}

/// That the world exports `entry` as `func(entry: string) -> s64`, or, on a host
/// that keeps instances, `func(entry: string, handle: u64) -> s64`.
fn check_entry(
    resolve: &Resolve,
    world: WorldId,
    entry: &str,
    by_handle: bool,
) -> Result<(), String> {
    let f = super::tasks_load::export(resolve, world, entry)?;
    let wanted = 1 + usize::from(by_handle);
    let takes_name = f.params.len() == wanted && unalias(resolve, &f.params[0].ty) == Type::String;
    let takes_handle =
        !by_handle || f.params.get(1).map(|p| unalias(resolve, &p.ty)) == Some(Type::U64);
    let gives_int = f.result.map(|t| unalias(resolve, &t)) == Some(Type::S64);
    match (takes_name && takes_handle && gives_int, by_handle) {
        (true, _) => Ok(()),
        (false, false) => Err(format!(
            "the entry `{entry}` must be `func(entry: string) -> s64`: the body's name in, \
             its int out"
        )),
        (false, true) => Err(format!(
            "the entry `{entry}` of a host that keeps instances must be \
             `func(entry: string, handle: u64) -> s64`: the body's name and the handle it \
             runs for in, its int out"
        )),
    }
}
