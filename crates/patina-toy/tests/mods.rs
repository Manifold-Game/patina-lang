//! `conformance/mods/`: mods working together on the toy host, each program several
//! mods ([`patina_toy::mods`]).
//!
//! Each program's mods are built in order, each against the interfaces of the mods
//! it uses, registered with the host's router (which may refuse them: the
//! transcript then says why, and nothing runs), and run together as the `// run:`
//! line says on three runners: the interpreter (each mod checked by the database and
//! lowered, the call ABI's code the generic backend's), the built core modules on
//! wasmi, and the components on wasmtime. The three transcripts must be the same,
//! and that one must be `<name>.out`. `PATINA_BLESS=1` writes each `.out`.

mod support {
    // Each test crate uses some of the runner: one mod, or several.
    #[allow(dead_code)]
    pub mod component;
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use patina_link::generic::GenericLinked;
use patina_link::generic::calls::{CallTable, Router};
use patina_toy::mods::{self, ModSpec};
use patina_toy::run::interp::Refused;
use patina_toy::run::interp::mods::{InterpMods, compile_mod};
use patina_toy::run::{self, Plan, Schedule, Transcript};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/mods")
}

fn render(text: &str, d: &[patina_sema::Diagnostic]) -> String {
    let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
    patina_interp::front::render(text, &errors)
}

/// The router with each loaded mod registered, in order, its dependencies as its
/// manifest declares them, less the plan's undeclared ones; or why one is refused.
fn router(specs: &[ModSpec], tables: &[CallTable], plan: &Plan) -> Result<Router, String> {
    let mut r = Router::new();
    for (spec, table) in specs.iter().zip(tables).filter(|(s, _)| !s.unloaded) {
        let mut deps = spec.deps.clone();
        for (m, dep) in &plan.undeclared {
            if *m == spec.id {
                deps.remove(dep);
            }
        }
        r.register(&spec.id, &deps, table.clone())?;
    }
    Ok(r)
}

/// The program `src` on all three runners: their one transcript, or why not.
fn transcript(src: &str) -> Result<String, String> {
    let plan = Plan::of_script(src)?;
    let specs = mods::parse(src)?;
    let built = mods::build_all(&specs, &render)?;
    let tables: Vec<CallTable> = built
        .iter()
        .map(|b| {
            GenericLinked::of(&b.linked)
                .expect("a generic link")
                .calls
                .clone()
        })
        .collect();
    for (b, t) in built.iter().zip(&tables) {
        assert_eq!(
            CallTable::from_component(&b.linked.component)?.as_ref(),
            Some(t),
            "the component carries the mod's call table"
        );
    }
    let mut compiled = Vec::new();
    for (spec, analysis) in specs.iter().zip(mods::analyse_all(&specs, &render)?) {
        let (c, table) = compile_mod(&analysis).map_err(|r| match r {
            Refused::Mistakes(d) => format!("the front end: {}", render(&spec.text, &d)),
            Refused::Broken(e) => format!("the interpreter tier: {e}"),
        })?;
        compiled.push((spec.id.clone(), c, table));
    }
    for ((_, _, mine), built) in compiled.iter().zip(&tables) {
        assert_eq!(
            mine, built,
            "the interpreter makes the call table the build makes"
        );
    }
    let router = match router(&specs, &tables, &plan) {
        Ok(r) => r,
        Err(why) => {
            let t = Transcript {
                refused: Some(why),
                ..Transcript::default()
            };
            return Ok(t.render());
        }
    };
    let loaded: Vec<usize> = (0..specs.len()).filter(|i| !specs[*i].unloaded).collect();
    let mut schedules = Vec::new();
    for &i in &loaded {
        schedules.push((specs[i].id.as_str(), Schedule::of(&built[i].units)?));
    }
    let schedule = mods::schedule(&schedules);

    let worlds: Vec<_> = (compiled.into_iter().enumerate())
        .filter(|(i, _)| loaded.contains(i))
        .map(|(_, (id, c, _))| (id, c))
        .collect();
    let mut interp = InterpMods::new(&worlds, router.clone(), BTreeMap::new());
    let one = run::drive(&mut interp, &schedule, &plan)?;
    let cores: Vec<_> = (loaded.iter())
        .map(|&i| (specs[i].id.clone(), built[i].linked.core.clone()))
        .collect();
    let mut wasm = run::wasm::Wasm::together(&cores, router.clone(), BTreeMap::new())?;
    let two = run::drive(&mut wasm, &schedule, &plan)?;
    let components: Vec<_> = (loaded.iter())
        .map(|&i| (specs[i].id.clone(), built[i].linked.component.clone()))
        .collect();
    let mut component =
        support::component::ComponentTier::together(&components, router, BTreeMap::new())?;
    let three = run::drive(&mut component, &schedule, &plan)?;
    let (one, two, three) = (one.render(), two.render(), three.render());
    if one != two || one != three {
        return Err(format!(
            "the runners disagree:\n--- interpreter\n{one}--- wasmi\n{two}--- wasmtime\n{three}"
        ));
    }
    Ok(one)
}

#[test]
fn mods_run_together_the_same_on_every_runner() {
    let mut failures = Vec::new();
    let mut all: Vec<PathBuf> = std::fs::read_dir(root())
        .expect("the folder")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "pta"))
        .collect();
    all.sort();
    assert!(all.len() >= 6, "the programs: {}", all.len());
    for path in all {
        let src = std::fs::read_to_string(&path).expect("a program");
        let want = path.with_extension("out");
        match transcript(&src) {
            Ok(got) if std::env::var_os("PATINA_BLESS").is_some() => {
                std::fs::write(&want, got).expect("the expectation");
            }
            Ok(got) => match std::fs::read_to_string(&want) {
                Ok(w) if w.replace("\r\n", "\n") == got => {}
                Ok(w) => failures.push(format!("{}:\n--- want\n{w}--- got\n{got}", want.display())),
                Err(_) => failures.push(format!("{}: missing; got\n{got}", want.display())),
            },
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
