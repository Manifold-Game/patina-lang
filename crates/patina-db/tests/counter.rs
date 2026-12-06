//! The first slice's mod, compiled through every stage against Manifold's real host
//! bundle (the engine checkout linked at `engine/`, or `PATINA_MANIFOLD_ENGINE`):
//! the component is valid, keeps its core module's function numbers, carries a
//! debug section whose lines are the source's, declares the parts, and an edit
//! recompiles only what it touched. Without an engine it fails
//! (`review_driver_support/engine.rs`).

use patina_manifold::ManifoldLinked;
use std::path::PathBuf;
use std::sync::Arc;

use patina_backend::ShapeLedger;
use patina_db::Db;
use patina_host::Value;
use patina_manifold::Backend;
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::backend;

fn source() -> String {
    std::fs::read_to_string(root().join("tests/mods/patina-counter/scripts/counter.pta")).unwrap()
}

fn hud() -> String {
    std::fs::read_to_string(root().join("tests/mods/patina-counter/assets/ui/hud/counter.ui.ron"))
        .unwrap()
}

fn db(backend: Arc<Backend>, src: &str) -> Db {
    let mut db = Db::new(backend);
    db.set_file("scripts/counter.pta", src.to_string());
    db.set_screen("assets/ui/hud/counter.ui.ron", hud());
    db
}

fn line_of(src: &str, needle: &str) -> u32 {
    src.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1
}

#[test]
fn the_counter_compiles_to_a_component_with_its_lines() {
    let Some(backend) = backend() else { return };
    let src = source();
    let mut db = db(Arc::clone(&backend), &src);
    let build = db.build("patina-counter", &ShapeLedger::default());
    assert!(!build.has_errors(), "{:?}", build.diagnostics);
    let linked = build.linked.expect("linked");

    // A valid component whose first core module is ours, function numbers and all.
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("the component validates");
    let cores = patina_wasm::component::core_modules(&linked.component);
    let ours = patina_wasm::debug::find(&linked.core, patina_manifold::DEBUG_SECTION)
        .expect("our debug section");
    let embedded = patina_wasm::debug::find(&cores[0], patina_manifold::DEBUG_SECTION)
        .expect("the embedded module keeps the section");
    assert_eq!(
        ours, embedded,
        "the debug section survives componentization"
    );
    // The embedded module has the functions ours has, numbered as ours: the same
    // imports (a function's number counts them), the same number of functions, and
    // the same bodies, byte for byte, in the same order.
    let numbering = |m: &[u8]| {
        let (mut imports, mut functions, mut bodies) = (0u32, 0u32, Vec::new());
        for payload in wasmparser::Parser::new(0).parse_all(m) {
            match payload.expect("a wasm module") {
                wasmparser::Payload::ImportSection(s) => imports += s.count(),
                wasmparser::Payload::FunctionSection(s) => functions += s.count(),
                wasmparser::Payload::CodeSectionEntry(body) => {
                    bodies.push(m[body.range()].to_vec());
                }
                _ => {}
            }
        }
        (imports, functions, bodies)
    };
    let (ours_numbered, embedded_numbered) = (numbering(&linked.core), numbering(&cores[0]));
    assert!(ours_numbered.0 > 0 && ours_numbered.1 > 0);
    assert_eq!(ours_numbered.1 as usize, ours_numbered.2.len());
    assert_eq!(
        ours_numbered, embedded_numbered,
        "function numbers survive componentization"
    );

    // The debug section names the handler where it is, and its statements' lines.
    let debug = patina_wasm::debug::parse(&ours).unwrap();
    assert_eq!(debug.files[0].1, "scripts/counter.pta");
    let (func, name, _, line) = debug
        .functions
        .iter()
        .find(|f| f.1 == "Counter.use")
        .cloned()
        .expect("the handler's record");
    assert_eq!(
        (name.as_str(), line),
        ("Counter.use", line_of(&src, "on use("))
    );
    let (_, rows) = debug.lines.iter().find(|(f, _)| *f == func).unwrap();
    let lines: Vec<u32> = rows.iter().map(|r| r.2).collect();
    for needle in ["clicks += 1", "let lap", "if lap", "by.tell"] {
        assert!(
            lines.contains(&line_of(&src, needle)),
            "{needle}: {lines:?}"
        );
    }
    // `+=` can fault (past the largest int): its site is the line it is on. (`% 10`
    // cannot since perf-opt-1: a divisor that is a constant other than 0 and -1
    // needs no check.)
    assert!(
        debug
            .sites
            .iter()
            .any(|s| s.2 == line_of(&src, "clicks += 1"))
    );
    assert!(debug.labels.iter().any(|l| l.1 == "Counter.use"));

    // The declarations: the base part and the synced part, persisted at version 1.
    let schemas = &backend.bundle.schemas;
    let decl = patina_host::value::decode(
        schemas,
        &schemas.payloads["mod-declarations"].shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode");
    let Some(Value::Option(Some(script))) = decl.field("script") else {
        panic!("no script decls")
    };
    let Some(Value::List(parts)) = script.field("parts") else {
        panic!()
    };
    let names: Vec<_> = parts
        .iter()
        .map(|p| p.field("component").cloned().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![Value::str("counter"), Value::str("counter--public")]
    );

    // contract.toml lists the host functions it calls, signed.
    assert!(linked.manifold().contract_toml.contains("name = \"tell\""));
    assert!(linked.manifold().contract_toml.contains("sig = \"sig1:"));
}

#[test]
fn an_edit_recompiles_only_what_it_touched() {
    let Some(backend) = backend() else { return };
    let src = source();
    let mut db = db(backend, &src);
    let first = db.build("patina-counter", &ShapeLedger::default());
    assert_eq!((first.stats.checked, first.stats.lowered), (1, 1));

    // A comment added above: the body is the same, only moved.
    db.set_file(
        "scripts/counter.pta",
        format!("// moved down a line\n{src}"),
    );
    let moved = db.build("patina-counter", &ShapeLedger::default());
    assert_eq!((moved.stats.checked, moved.stats.checks_reused), (0, 1));
    assert!(moved.linked.is_some());

    // The handler's body changed: it alone is checked and lowered again.
    db.set_file("scripts/counter.pta", src.replace("% 10", "% 5"));
    let edited = db.build("patina-counter", &ShapeLedger::default());
    assert_eq!((edited.stats.checked, edited.stats.lowered), (1, 1));
}

#[test]
fn a_type_error_points_at_its_line_and_builds_nothing() {
    let Some(backend) = backend() else { return };
    let src = source().replace("clicks += 1", "clicks += \"a\"");
    let mut db = db(backend, &src);
    let build = db.build("patina-counter", &ShapeLedger::default());
    assert!(build.linked.is_none());
    let d = &build.diagnostics[0];
    let at = LineIndex::new(&src).line_col(d.range.start);
    assert_eq!(at.line, line_of(&src, "clicks += \"a\""));
    assert_eq!(&src[d.range.start as usize..d.range.end as usize], "\"a\"");
    assert_eq!(d.file, "scripts/counter.pta");
}

#[test]
fn a_hud_binding_to_an_unsynced_var_is_an_error_in_the_screen() {
    let Some(backend) = backend() else { return };
    let src = source().replace("sync var clicks", "var clicks");
    let mut db = db(backend, &src);
    let build = db.build("patina-counter", &ShapeLedger::default());
    assert!(build.linked.is_none());
    assert_eq!(build.diagnostics[0].code, "P0603");
    assert_eq!(build.diagnostics[0].file, "assets/ui/hud/counter.ui.ron");
}
