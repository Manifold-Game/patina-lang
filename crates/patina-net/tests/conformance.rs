//! `conformance/net/`: programs on the net host, each on many nodes.
//!
//! A program (`<name>.pta`), one mod and its versions or several mods
//! ([`Program::of`]), makes its nodes and runs as its `// run:` line says on three
//! runners: the interpreter over the front end's output, a world for each mod on
//! each node; the built components' core modules on wasmi, a pool of instances of
//! each over the host's copies; and the components themselves on wasmtime.
//! The three transcripts must be the same, and that one must be `<name>.out`.
//! `PATINA_BLESS=1` writes each `.out` from what the compiler does now, for review.

mod support {
    pub mod component;
}

use std::path::{Path, PathBuf};

use patina_net::run::build::Program;
use patina_net::run::{interp, wasm};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/net")
}

fn render(text: &str, d: &[patina_sema::Diagnostic]) -> String {
    let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
    patina_interp::front::render(text, &errors)
}

/// The program `src` on every runner: their one transcript, or why not.
fn transcript(src: &str) -> Result<String, String> {
    let program = Program::of(src, &render)?;
    let codes = interp::compile_program(&program)?;
    for (m, versions) in program.mods.iter().zip(&codes) {
        for (built, code) in m.versions.iter().zip(versions) {
            assert_eq!(
                code.table,
                built.table()?,
                "the interpreter makes the call table the build makes"
            );
        }
    }
    let mut tier = interp::NetInterp::new(&program, &codes)?;
    let one = program.drive(&mut tier)?.render();
    let mut tier = wasm::NetWasm::new(&program)?;
    let two = program.drive(&mut tier)?.render();
    let mut tier = support::component::ComponentTier::new(&program)?;
    let three = program.drive(&mut tier)?.render();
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
