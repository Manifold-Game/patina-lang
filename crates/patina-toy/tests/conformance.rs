//! `conformance/core/`: the language's rules, each a program on the toy host.
//!
//! A program (`<name>.pta`) runs as its `// run:` line says ([`Plan::of_script`]) on
//! three runners: the interpreter over the front end's output, the built
//! component's core module on wasmi, and the component itself on wasmtime. Each
//! gives a transcript (the lines printed, the answer, the store), the three must be
//! the same, and that one must be `<name>.out`. A mistake (`mistakes/<name>.pta`)
//! must fail to build with `<name>.err` as its first error (`line:col CODE
//! message`), the same from the database's build and the front end's check.
//!
//! `PATINA_BLESS=1` writes each `.out` and `.err` from what the compiler does now,
//! for review.

mod support {
    // Each test crate uses some of the runner: one mod, or several.
    #[allow(dead_code)]
    pub mod component;
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use patina_backend::ShapeLedger;
use patina_link::carry::{UnitShape, WaitShape};
use patina_link::generic::GenericLinked;
use patina_toy::run::interp::Refused;
use patina_toy::run::{self, Next, Plan, Schedule, Version};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/core")
}

fn scripts(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("the folder")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "pta"))
        .collect();
    out.sort();
    out
}

fn bless() -> bool {
    std::env::var_os("PATINA_BLESS").is_some()
}

/// Check `got` against the file `want`, or write it when blessing.
fn expect(want: &Path, got: &str, failures: &mut Vec<String>) {
    if bless() {
        std::fs::write(want, got).expect("the expectation");
        return;
    }
    match std::fs::read_to_string(want) {
        Ok(w) if w.replace("\r\n", "\n") == got => {}
        Ok(w) => failures.push(format!("{}:\n--- want\n{w}--- got\n{got}", want.display())),
        Err(_) => failures.push(format!("{}: missing; got\n{got}", want.display())),
    }
}

/// The program `src` on all three runners: their one transcript, or why not. A
/// program of several versions ([`run::versions`]) is built version by version, and
/// its plan's swaps take each up in turn.
fn transcript(src: &str) -> Result<String, String> {
    let plan = Plan::of_script(src)?;
    let texts = run::versions(src);
    let render = |text: &str, d: &[patina_sema::Diagnostic]| {
        patina_interp::front::render(
            text,
            &d.iter()
                .filter(|d| d.is_error())
                .cloned()
                .collect::<Vec<_>>(),
        )
    };
    // Each version is built against the shape ledger of the versions released
    // before it: a release records its build's parts, a swap records nothing.
    let mut ledger = ShapeLedger::default();
    let mut builds = Vec::new();
    for (k, text) in texts.iter().enumerate() {
        // At the front end's path, so a file's top-level unit has one name in both.
        let file = patina_interp::front::FILE;
        let built = patina_toy::build::build_against(
            "core",
            &[(file.into(), text.clone())],
            &ledger,
        )
        .map_err(|d| format!("the build: {}", render(text, &d)))?;
        if plan
            .nexts
            .get(k)
            .is_some_and(|(_, how)| *how == Next::Release)
        {
            ledger = built.ledger.clone();
        }
        builds.push(built);
    }
    let mut compiled = Vec::new();
    for (text, built) in texts.iter().zip(&builds) {
        // What each unit's upgrade reads, as the build found it in the ledger.
        let reads: BTreeMap<_, _> = built
            .units
            .iter()
            .filter_map(|u| Some((u.name.clone(), u.upgrade.as_ref()?.old_fields.clone())))
            .collect();
        compiled.push(
            run::interp::compile_reading(text, reads).map_err(|r| match r {
                Refused::Mistakes(d) => format!("the front end: {}", render(text, &d)),
                Refused::Broken(e) => format!("the interpreter tier: {e}"),
            })?,
        );
    }
    let mut versions = Vec::new();
    for c in &compiled {
        versions.push(Version {
            schedule: Schedule::of(&c.units)?,
            shapes: c
                .units
                .iter()
                .map(|u| UnitShape::of(u, &c.prelude))
                .collect(),
            waits: WaitShape::of(c.bodies.iter().map(|b| &b.lowered)),
        });
    }
    let mut kept_at = Vec::new();
    let (mut cores, mut components) = (Vec::new(), Vec::new());
    for (built, version) in builds.iter().zip(&versions) {
        assert_eq!(
            Schedule::of(&built.units)?,
            version.schedule,
            "the build and the front end see the same handlers"
        );
        let linked = GenericLinked::of(&built.linked).expect("a generic link");
        assert_eq!(
            linked.shapes, version.shapes,
            "the build and the front end see the same vars"
        );
        assert_eq!(
            linked.waits, version.waits,
            "the build and the front end see the same waits"
        );
        kept_at.push(linked.versions.clone());
        cores.push(built.linked.core.clone());
        components.push(built.linked.component.clone());
    }
    let mut interp = run::interp::Interp::released(&compiled, kept_at, BTreeMap::new())?;
    let one = run::drive_versions(&mut interp, &versions, &plan)?;

    let mut wasm = run::wasm::Wasm::versions(&cores, BTreeMap::new())?;
    let two = run::drive_versions(&mut wasm, &versions, &plan)?;
    let mut component = support::component::ComponentTier::versions(&components, BTreeMap::new())?;
    let three = run::drive_versions(&mut component, &versions, &plan)?;
    let (one, two, three) = (one.render(), two.render(), three.render());
    if one != two || one != three {
        return Err(format!(
            "the runners disagree:\n--- interpreter\n{one}--- wasmi\n{two}--- wasmtime\n{three}"
        ));
    }
    Ok(one)
}

#[test]
fn every_program_runs_the_same_on_every_runner() {
    let mut failures = Vec::new();
    let all = scripts(&root());
    assert!(all.len() >= 20, "the core programs: {}", all.len());
    for path in all {
        let src = std::fs::read_to_string(&path).expect("a program");
        match transcript(&src) {
            Ok(t) => expect(&path.with_extension("out"), &t, &mut failures),
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// A diagnostic as `line:col CODE message`.
fn line(src: &str, d: &patina_sema::Diagnostic) -> String {
    patina_interp::front::render(src, std::slice::from_ref(d))
}

#[test]
fn every_mistake_says_its_first_error() {
    let mut failures = Vec::new();
    let all = scripts(&root().join("mistakes"));
    assert!(all.len() >= 8, "the core mistakes: {}", all.len());
    for path in all {
        let src = std::fs::read_to_string(&path).expect("a mistake");
        let built = patina_toy::build::build("core", &[("scripts/main.pta".into(), src.clone())]);
        let Err(diags) = built else {
            failures.push(format!("{}: built", path.display()));
            continue;
        };
        let Some(first) = diags.iter().find(|d| d.is_error()) else {
            failures.push(format!("{}: no error", path.display()));
            continue;
        };
        let got = line(&src, first);
        let front = match run::interp::compile(&src) {
            Err(Refused::Mistakes(d)) => d,
            _ => Vec::new(),
        };
        match front.iter().find(|d| d.is_error()) {
            Some(f) if line(&src, f) == got => {}
            other => failures.push(format!(
                "{}: the build says {got:?}, the front end {:?}",
                path.display(),
                other.map(|f| line(&src, f))
            )),
        }
        expect(&path.with_extension("err"), &got, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
