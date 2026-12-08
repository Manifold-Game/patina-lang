//! Generated programs on the toy host's three runners, as its own tests run them
//! (`patina-toy/tests/mods.rs`): the PIR interpreter over the database's analysis,
//! the built core modules on wasmi, and the built components on wasmtime
//! ([`crate::component`], the toy's own support file).
//!
//! - [`component_answers`]: a program of one mod, built through the generic backend,
//!   its `go` run as a component on wasmtime and its answers read back from its saved
//!   state ([`crate::state`]): the differential test's fifth path.
//! - [`Mods`]: a program of several mods, built and registered as the toy loads them;
//!   [`Mods::tiers`] makes the three runners, which a test drives with
//!   [`patina_toy::run::drive`] or one run at a time.

use std::collections::BTreeMap;

use patina_link::generic::GenericLinked;
use patina_link::generic::calls::{CallTable, Router};
use patina_sema::Diagnostic;
use patina_toy::mods::{self, ModSpec};
use patina_toy::run::interp::Refused;
use patina_toy::run::interp::mods::{InterpMods, ModCode, compile_mod};
use patina_toy::run::{Schedule, Stop, Tier, wasm::Wasm};

use crate::component::ComponentTier;
use crate::programs::{COMPONENT, Outcome};
use crate::state::{self, Plain};

/// A build's errors as the front end writes them.
pub fn render(text: &str, d: &[Diagnostic]) -> String {
    let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
    patina_interp::front::render(text, &errors)
}

/// The place a fault's words start with (`scripts/main.pta:9: `), taken off: what
/// is left is what the other compiled paths say.
fn reason(words: &str) -> String {
    let mut parts = words.splitn(3, ": ");
    match (parts.next(), parts.next(), parts.next()) {
        (Some(place), Some(rest), Some(more)) if place.contains(".pta:") => {
            format!("{rest}: {more}")
        }
        (Some(place), Some(rest), None) if place.contains(".pta:") => rest.to_string(),
        _ => words.to_string(),
    }
}

/// The one-mod program `src` built by the toy's backend, its `L.go` run as a component
/// on wasmtime, and each of `outs` read back from what the module keeps.
pub fn component_answers(src: &str, outs: &[(String, Plain)]) -> Result<Outcome, String> {
    let file = patina_interp::front::FILE;
    let built = patina_toy::build::build("game", &[(file.into(), src.to_string())])
        .map_err(|d| format!("the toy's build: {}", render(src, &d)))?;
    let mut tier = ComponentTier::new(&built.linked.component, BTreeMap::new())?;
    match tier.run(&format!("{COMPONENT}.go")) {
        Ok(_) => {}
        Err(Stop::Fault) => {
            let words = tier.take_fault().unwrap_or_default();
            return Ok(Outcome::Fault(reason(&words)));
        }
        Err(Stop::Broken(e)) => return Err(format!("wasmtime: {e}")),
    }
    let blob = tier.save_state(0)?;
    let answers = outs
        .iter()
        .map(|(n, plain)| Ok((n.clone(), state::var(&blob, COMPONENT, n, *plain)?)))
        .collect::<Result<_, String>>()?;
    Ok(Outcome::Done(answers))
}

/// A program of several mods, built and registered as the toy loads them.
pub struct Mods {
    pub specs: Vec<ModSpec>,
    /// Each loaded mod's interpreter code, in load order.
    code: Vec<ModCode>,
    /// Each loaded mod's id and core module.
    cores: Vec<(String, Vec<u8>)>,
    /// Each loaded mod's id and component.
    components: Vec<(String, Vec<u8>)>,
    router: Router,
    /// When the runner runs each body, every loaded mod's, named by its mod.
    pub schedule: Schedule,
}

/// Why a program of several mods didn't load.
#[derive(Debug)]
pub enum NotLoaded {
    /// A mod didn't build, or the runners couldn't be made: the generator's mistake
    /// or the compiler's.
    Broken(String),
    /// The host's router refused the mods together: why.
    Refused(String),
}

/// A runner, by its name.
pub type Named<'m> = (&'static str, Box<dyn Tier + 'm>);

impl Mods {
    /// Each mod of `specs` built in order against the interfaces of those it uses,
    /// checked and lowered for the interpreter, and the loaded ones registered with
    /// the router. The build's call tables must be the interpreter's and the
    /// component's own.
    pub fn load(specs: Vec<ModSpec>) -> Result<Mods, NotLoaded> {
        let broken = NotLoaded::Broken;
        let built = mods::build_all(&specs, &render).map_err(broken)?;
        let mut tables = Vec::new();
        for b in &built {
            let table = GenericLinked::of(&b.linked)
                .ok_or_else(|| broken("not a generic link".into()))?
                .calls
                .clone();
            let carried = CallTable::from_component(&b.linked.component).map_err(broken)?;
            if carried.as_ref() != Some(&table) {
                return Err(broken("the component carries another call table".into()));
            }
            tables.push(table);
        }
        let analyses = mods::analyse_all(&specs, &render).map_err(broken)?;
        let mut code = Vec::new();
        for ((spec, analysis), table) in specs.iter().zip(analyses).zip(&tables) {
            let c = compile_mod(&analysis).map_err(|r| match r {
                Refused::Mistakes(d) => {
                    broken(format!("the front end: {}", render(&spec.text, &d)))
                }
                Refused::Broken(e) => broken(format!("the interpreter tier: {e}")),
            })?;
            if &c.table != table {
                return Err(broken(format!(
                    "`{}`: the interpreter's call table is not the build's",
                    spec.id
                )));
            }
            code.push(c);
        }
        let mut router = Router::new();
        let loaded: Vec<usize> = (0..specs.len()).filter(|i| !specs[*i].unloaded).collect();
        for &i in &loaded {
            router
                .register(&specs[i].id, &specs[i].deps, tables[i].clone())
                .map_err(NotLoaded::Refused)?;
        }
        let mut schedules = Vec::new();
        for &i in &loaded {
            let s = Schedule::of(&built[i].units).map_err(broken)?;
            schedules.push((specs[i].id.as_str(), s));
        }
        let schedule = mods::schedule(&schedules);
        let pick = |what: fn(&patina_backend::Linked) -> &Vec<u8>| {
            loaded
                .iter()
                .map(|&i| (specs[i].id.clone(), what(&built[i].linked).clone()))
                .collect::<Vec<_>>()
        };
        let cores = pick(|l| &l.core);
        let components = pick(|l| &l.component);
        let code = code
            .into_iter()
            .enumerate()
            .filter(|(i, _)| loaded.contains(i))
            .map(|(_, c)| c)
            .collect();
        Ok(Mods {
            specs,
            code,
            cores,
            components,
            router,
            schedule,
        })
    }

    /// The three runners, each fresh, by name: the interpreter, wasmi and wasmtime.
    pub fn tiers(&self) -> Result<Vec<Named<'_>>, String> {
        let interp = InterpMods::new(&self.code, self.router.clone(), BTreeMap::new());
        let wasm = Wasm::together(&self.cores, self.router.clone(), BTreeMap::new())?;
        let component =
            ComponentTier::together(&self.components, self.router.clone(), BTreeMap::new())?;
        Ok(vec![
            ("the interpreter", Box::new(interp)),
            ("wasmi", Box::new(wasm)),
            ("wasmtime", Box::new(component)),
        ])
    }
}
