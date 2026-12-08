//! `conformance/net/`: programs on the net host, each on many nodes.
//!
//! A program (`<name>.pta`) makes its nodes and runs as its `// run:` line says
//! ([`Plan::of_script`]) on three runners: the interpreter over the front end's
//! output, a world for each node; the built component's core module on wasmi, a
//! pool of instances over the host's copies; and the component itself on wasmtime.
//! The three transcripts must be the same, and that one must be `<name>.out`.
//! `PATINA_BLESS=1` writes each `.out` from what the compiler does now, for review.

mod support {
    pub mod component;
}

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use patina_link::generic::GenericLinked;

use patina_net::run::{self, Plan, Schedule, build, interp, wasm};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/net")
}

fn render(text: &str, d: &[patina_sema::Diagnostic]) -> String {
    let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
    patina_interp::front::render(text, &errors)
}

/// The program `src` on every runner: their one transcript, or why not.
fn transcript(src: &str) -> Result<String, String> {
    let plan = Plan::of_script(src)?;
    let built = build::build(src, &render)?;
    let schedule = Schedule::of(&built.units)?;
    let nodes = plan.carried(&built.units)?;
    let code = interp::compile(&built.analysis)?;
    let mut tier = interp::NetInterp::new(&code, &nodes)?;
    let one = run::drive(&mut tier, &schedule, &plan, &built.units)?.render();
    let table = GenericLinked::of(&built.linked)
        .ok_or("the build is no generic link")?
        .calls
        .clone();
    assert_eq!(
        code.table, table,
        "the interpreter makes the call table the build makes"
    );
    let named: Vec<(u64, BTreeSet<String>)> = (plan.nodes.iter())
        .map(|(h, us)| (*h, us.iter().cloned().collect()))
        .collect();
    let mut tier = wasm::NetWasm::new(
        &built.linked.core,
        build::MOD_ID,
        table.clone(),
        named.clone(),
    )?;
    let two = run::drive(&mut tier, &schedule, &plan, &built.units)?.render();
    let component = &built.linked.component;
    let mut tier = support::component::ComponentTier::new(component, build::MOD_ID, table, named)?;
    let three = run::drive(&mut tier, &schedule, &plan, &built.units)?.render();
    if one != two || one != three {
        return Err(format!(
            "the runners disagree:
--- interpreter
{one}--- wasmi
{two}--- wasmtime
{three}"
        ));
    }
    Ok(one)
}

#[test]
fn programs_run_the_same_on_every_runner() {
    let mut failures = Vec::new();
    let mut all: Vec<PathBuf> = std::fs::read_dir(root())
        .expect("the folder")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "pta"))
        .collect();
    all.sort();
    assert!(!all.is_empty(), "no programs");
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
