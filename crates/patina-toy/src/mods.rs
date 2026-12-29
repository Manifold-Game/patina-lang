//! Several mods in one run: a program of several mods, each built against the
//! interfaces of the mods it depends on, and run together on one toy host, which
//! routes the calls between them ([`patina_link::generic::calls::Router`]).
//!
//! A program of several mods writes each after a line that names it and the mods it
//! uses, the plan's line first:
//!
//! ```text
//! // run: call door::Door.total
//! // mod belts
//! pub actor Belt { … }
//! // mod door uses belts, lamps?
//! actor Door { … }
//! ```
//!
//! `lamps?` is an optional dependency: its names exist only inside `if mod lamps`.
//! `// mod lamps unloaded` builds a mod for its dependents to build against, and
//! doesn't load it. The mods are built and loaded in the order written, so a mod
//! comes after the mods it uses. A body is named by its mod (`door::Door.start`);
//! every mod's `on start` runs, in that order, then each tick every mod's ticks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::{Analysis, Db};
use patina_link::generic::GenericLinked;
use patina_link::generic::calls::{CallTable, Router};
use patina_sema::Diagnostic;
use patina_sema::interface::Interface;

use crate::ToyHost;
use crate::build::Built;
use crate::run::Schedule;

/// The line that starts a mod of a program of several.
pub const MOD_LINE: &str = "// mod ";

/// One mod of a program: its id, the mods it uses (each with whether it is
/// optional), whether the run loads it, and its script.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModSpec {
    pub id: String,
    pub deps: BTreeMap<String, bool>,
    pub unloaded: bool,
    pub text: String,
}

/// The mods of a program, in order; none when it writes no [`MOD_LINE`] (a program
/// of one mod). The lines before the first mod (the plan's) are no mod's.
pub fn parse(src: &str) -> Result<Vec<ModSpec>, String> {
    let mut out: Vec<ModSpec> = Vec::new();
    for line in src.split_inclusive('\n') {
        let Some(head) = line.trim().strip_prefix(MOD_LINE.trim_end()) else {
            if let Some(m) = out.last_mut() {
                m.text.push_str(line);
            }
            continue;
        };
        let mut words = head.split(|c: char| c.is_whitespace() || c == ',');
        let mut words = words.by_ref().filter(|w| !w.is_empty());
        let id = words
            .next()
            .ok_or_else(|| format!("`{}` names no mod", line.trim()))?;
        // A mod's files are named by its id, so an id is a name and never a path.
        if !is_mod_id(id) {
            return Err(format!(
                "`{}`: `{id}` can't be a mod's id, which is letters, digits, `_` and `-`",
                line.trim()
            ));
        }
        let mut spec = ModSpec {
            id: id.to_string(),
            ..ModSpec::default()
        };
        let mut uses = false;
        for w in words {
            match w {
                "uses" => uses = true,
                "unloaded" => spec.unloaded = true,
                dep if uses => {
                    let (dep, optional) = match dep.strip_suffix('?') {
                        Some(d) => (d, true),
                        None => (dep, false),
                    };
                    spec.deps.insert(dep.to_string(), optional);
                }
                other => {
                    return Err(format!(
                        "`{}`: `{other}` isn't `uses` or `unloaded`",
                        line.trim()
                    ));
                }
            }
        }
        out.push(spec);
    }
    Ok(out)
}

/// Whether `id` can be a mod's id here: letters, digits, `_` and `-`.
pub(crate) fn is_mod_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A database over host `backend` for mod `spec`, its dependencies' interfaces from
/// `interfaces` (each mod built before it, by id).
fn db_for(
    backend: &Arc<dyn HostBackend>,
    spec: &ModSpec,
    interfaces: &BTreeMap<String, Interface>,
) -> Result<Db, String> {
    let mut db = Db::new(backend.clone());
    let mut deps = Vec::new();
    for dep in spec.deps.keys() {
        let i = interfaces
            .get(dep)
            .ok_or_else(|| format!("`{}` uses `{dep}`, which no mod before it is", spec.id))?;
        deps.push(i.clone());
    }
    db.set_interfaces(deps);
    db.set_optional_deps(
        spec.deps
            .iter()
            .filter(|(_, o)| **o)
            .map(|(d, _)| d.clone())
            .collect::<BTreeSet<_>>(),
    );
    db.set_file("scripts/main.pta", spec.text.clone());
    Ok(db)
}

/// Each mod of `specs` built, in order, each against the interfaces of the mods
/// before it that it uses. `render` writes a mod's mistakes.
pub fn build_all(
    specs: &[ModSpec],
    render: &dyn Fn(&str, &[Diagnostic]) -> String,
) -> Result<Vec<Built>, String> {
    build_all_on(&toy(), specs, render)
}

/// The toy's backend, as the mods' databases take it.
fn toy() -> Arc<dyn HostBackend> {
    ToyHost.backend() as Arc<dyn HostBackend>
}

/// [`build_all`], on the host `backend` gives: what another test host's runner
/// (the net host's) builds a program of several mods with.
pub fn build_all_on(
    backend: &Arc<dyn HostBackend>,
    specs: &[ModSpec],
    render: &dyn Fn(&str, &[Diagnostic]) -> String,
) -> Result<Vec<Built>, String> {
    let mut interfaces = BTreeMap::new();
    let mut out = Vec::new();
    for spec in specs {
        let mut db = db_for(backend, spec, &interfaces)?;
        let build = db.build(&spec.id, &ShapeLedger::default());
        let built = crate::build::built(build)
            .map_err(|d| format!("`{}`: {}", spec.id, render(&spec.text, &d)))?;
        interfaces.insert(spec.id.clone(), db.interface(&spec.id));
        out.push(built);
    }
    Ok(out)
}

/// Each mod of `specs` checked, in order, as the database's front end knows it:
/// what the interpreter tier lowers ([`crate::run::interp::mods`]).
pub fn analyse_all(
    specs: &[ModSpec],
    render: &dyn Fn(&str, &[Diagnostic]) -> String,
) -> Result<Vec<Arc<Analysis>>, String> {
    analyse_all_on(&toy(), specs, render)
}

/// [`analyse_all`], on the host `backend` gives.
pub fn analyse_all_on(
    backend: &Arc<dyn HostBackend>,
    specs: &[ModSpec],
    render: &dyn Fn(&str, &[Diagnostic]) -> String,
) -> Result<Vec<Arc<Analysis>>, String> {
    let mut interfaces = BTreeMap::new();
    let mut out = Vec::new();
    for spec in specs {
        let mut db = db_for(backend, spec, &interfaces)?;
        db.set_keep_analysis(true);
        let checked = db.check(&spec.id, &ShapeLedger::default());
        if checked.diagnostics.iter().any(Diagnostic::is_error) {
            return Err(format!(
                "`{}`: {}",
                spec.id,
                render(&spec.text, &checked.diagnostics)
            ));
        }
        let analysis = db
            .analysis()
            .ok_or_else(|| format!("`{}`: the check kept nothing", spec.id))?;
        interfaces.insert(spec.id.clone(), db.interface(&spec.id));
        out.push(analysis);
    }
    Ok(out)
}

/// The schedule of mods running together: each mod's, its bodies named by the mod
/// (`door::Door.start`), the mods in order.
pub fn schedule(mods: &[(&str, Schedule)]) -> Schedule {
    let mut s = Schedule::default();
    for (id, m) in mods {
        let named = |q: &String| format!("{id}::{q}");
        s.starts.extend(m.starts.iter().map(named));
        s.ticks.extend(m.ticks.iter().map(named));
        s.timers
            .extend(m.timers.iter().map(|(q, n)| (named(q), *n)));
        s.entries.extend(m.entries.iter().map(named));
    }
    s
}

/// Whether `text` is written as several mods: a line that starts a mod
/// ([`MOD_LINE`]) before any code. A project whose one script is so runs its mods
/// together (`patina run`).
pub fn written_as_mods(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|l| l.starts_with(MOD_LINE) || (!l.is_empty() && !l.starts_with("//")))
        .is_some_and(|l| l.starts_with(MOD_LINE))
}

/// The host's router with each loaded mod of `specs` registered, in order, by its
/// call table (`tables`, in the same order), its dependencies as it declares them,
/// less the `undeclared` ones (each a mod and a dependency it leaves out of its
/// manifest); or why the router refuses one.
pub fn router(
    specs: &[ModSpec],
    tables: &[CallTable],
    undeclared: &[(String, String)],
) -> Result<Router, String> {
    let mut r = Router::new();
    for (spec, table) in specs.iter().zip(tables).filter(|(s, _)| !s.unloaded) {
        let mut deps = spec.deps.clone();
        for (m, dep) in undeclared {
            if *m == spec.id {
                deps.remove(dep);
            }
        }
        r.register(&spec.id, &deps, table.clone())?;
    }
    Ok(r)
}

/// The program `text`, several mods, built and run together on the toy's built
/// core modules (wasmi) as `plan` says, from `store`: what `patina run` does with a
/// project whose script is written as several mods. `render` writes a mod's
/// mistakes.
pub fn run_together(
    text: &str,
    plan: &crate::run::Plan,
    store: crate::run::store::Store,
    render: &dyn Fn(&str, &[Diagnostic]) -> String,
) -> Result<crate::run::Transcript, String> {
    let specs = parse(text)?;
    let built = build_all(&specs, render)?;
    let tables: Vec<CallTable> = (built.iter())
        .map(|b| GenericLinked::of(&b.linked).map(|g| g.calls.clone()))
        .collect::<Option<_>>()
        .ok_or("a mod built by another backend")?;
    let router = router(&specs, &tables, &plan.undeclared)?;
    let loaded: Vec<usize> = (0..specs.len()).filter(|i| !specs[*i].unloaded).collect();
    let mut schedules = Vec::new();
    for &i in &loaded {
        schedules.push((specs[i].id.as_str(), Schedule::of(&built[i].units)?));
    }
    let cores: Vec<_> = (loaded.iter())
        .map(|&i| (specs[i].id.clone(), built[i].linked.core.clone()))
        .collect();
    let mut tier = crate::run::wasm::Wasm::together(&cores, router, store)?;
    crate::run::drive(&mut tier, &schedule(&schedules), plan)
}

/// `door` and `Door.total` of `door::Door.total`.
pub fn split_entry(entry: &str) -> Option<(&str, &str)> {
    entry.split_once("::")
}
