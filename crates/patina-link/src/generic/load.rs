//! Loading a generic host: its prelude checked, its guest world found, and every
//! host function the prelude declares matched with its WIT function.

use std::collections::BTreeMap;

use patina_backend::PreludeSource;
use patina_host::{BindingId, HostBundle};
use patina_sema::HostPrelude;
use patina_wasm::abi::Layouts;
use wit_parser::{Resolve, Type, WorldId, WorldItem, WorldKey};

use crate::abi::{self, CallPlan, shape::unalias};

/// What a generic host is, once loaded.
pub(super) struct Loaded {
    pub prelude: HostPrelude,
    pub resolve: Resolve,
    pub world: WorldId,
    pub entry: String,
    pub plans: BTreeMap<BindingId, CallPlan>,
    pub guest: super::guest::GuestCalls,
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
    check_entry(&resolve, world, &guest.entry)?;
    let layouts = Layouts::new(&resolve);
    let mut plans = BTreeMap::new();
    // What code that computes only may call: what the host admits in `read` mode,
    // and what lowering computes itself.
    let mut reads = Vec::new();
    for member in prelude.all_members() {
        let Some(target) = member.target.as_deref() else {
            continue;
        };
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
        let plan = abi::plan(&resolve, &layouts, &prelude, member, &iface, &func)
            .map_err(|e| format!("`{target}` (`{}`): {e}", m.function))?;
        plans.insert(member.id, plan);
        reads.push((member.id, m.call_modes.iter().any(|c| c == "read")));
    }
    for (id, r) in reads {
        prelude.set_reads(id, r);
    }
    let calls = super::guest::calls(guest, &prelude, &plans)?;
    Ok(Loaded {
        prelude,
        resolve,
        world,
        entry: guest.entry.clone(),
        plans,
        guest: calls,
    })
}

/// A member's `function` (`toy:host/store#get`) as its interface, with the host's
/// contract version when it has one (`toy:host/store@0.1.0`), and its function.
fn function_of(function: &str, version: &str) -> Result<(String, String), String> {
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

/// That the world exports `entry` as `func(entry: string) -> s64`.
fn check_entry(resolve: &Resolve, world: WorldId, entry: &str) -> Result<(), String> {
    let w = &resolve.worlds[world];
    let f = w
        .exports
        .iter()
        .find_map(|(k, item)| match (k, item) {
            (WorldKey::Name(n), WorldItem::Function(f)) if n == entry => Some(f),
            _ => None,
        })
        .ok_or_else(|| format!("world `{}` exports no function `{entry}`", w.name))?;
    let takes_name = f.params.len() == 1 && unalias(resolve, &f.params[0].ty) == Type::String;
    let gives_int = f.result.map(|t| unalias(resolve, &t)) == Some(Type::S64);
    if takes_name && gives_int {
        Ok(())
    } else {
        Err(format!(
            "the entry `{entry}` must be `func(entry: string) -> s64`: the body's name in, \
             its int out"
        ))
    }
}
