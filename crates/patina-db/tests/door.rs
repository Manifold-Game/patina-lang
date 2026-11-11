//! Rung 2, the locked door (`examples/scripts/01-door`), through every stage against
//! Manifold's real host bundle: the two scripts check together and link, and each
//! deliberate mistake, put in place of the script it changes, gives exactly its
//! designed diagnostic: line, token, message, help and quick fix. Skipped when no
//! engine is linked.

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::Db;
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_sema::{Assets, Severity};
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn backend() -> Option<Arc<Backend>> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("engine"));
    if !engine
        .join("crates/manifold-wasm-abi/wit/host.json")
        .exists()
    {
        eprintln!("no engine linked; skipped");
        return None;
    }
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

fn door(file: &str) -> String {
    std::fs::read_to_string(root().join("examples/scripts/01-door").join(file)).unwrap()
}

fn db(backend: &Arc<Backend>, hinge: &str, locked_door: &str) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(Assets::parse(
        &std::fs::read_to_string(root().join("examples/assets.txt")).unwrap(),
    ));
    db.set_file("scripts/hinge.pta", hinge.to_string());
    db.set_file("scripts/locked_door.pta", locked_door.to_string());
    db
}

/// A field of a flat JSON object: a string or a number.
fn field(json: &str, key: &str) -> String {
    let start = json.find(&format!("\"{key}\"")).expect(key);
    let rest = &json[start + key.len() + 2..];
    let rest = rest[rest.find(':').unwrap() + 1..].trim_start();
    match rest.strip_prefix('"') {
        Some(s) => s[..s.find('"').unwrap()].replace("\\\"", "\""),
        None => rest
            .split([',', '\n', '}'])
            .next()
            .unwrap()
            .trim()
            .to_string(),
    }
}

#[test]
fn the_door_checks_and_links() {
    let Some(backend) = backend() else { return };
    let mut db = db(&backend, &door("hinge.pta"), &door("locked_door.pta"));
    let build = db.build("door", &Default::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    // The one call this host can't run yet is a warning at the call.
    let warnings: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .map(|d| (d.file.as_str(), d.code))
        .collect();
    assert_eq!(warnings, vec![("scripts/locked_door.pta", "P0905")]);
    let linked = build.linked.expect("a component");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("a valid component");
    // The functions keep their source names; the hinge's `toggle` is called by name.
    for name in [
        "Hinge.set_open",
        "Hinge.toggle",
        "LockedDoor.use(Player)",
        "LockedDoor.use",
        "patina.dispatch.LockedDoor.use",
    ] {
        assert!(linked.pir.function(name).is_some(), "{name}");
    }
}

#[test]
fn each_mistake_gives_its_designed_diagnostic() {
    let Some(backend) = backend() else { return };
    let mistakes = root().join("examples/scripts/01-door/mistakes");
    let mut names: Vec<String> = std::fs::read_dir(&mistakes)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".pta"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 5);
    for name in names {
        let src = std::fs::read_to_string(mistakes.join(&name)).unwrap();
        let expect =
            std::fs::read_to_string(mistakes.join(name.replace(".pta", ".expect.json"))).unwrap();
        // The mistake replaces the script declaring the same component.
        let (hinge, locked, file) = if src.contains("component Hinge") {
            (src.clone(), door("locked_door.pta"), "scripts/hinge.pta")
        } else {
            (door("hinge.pta"), src.clone(), "scripts/locked_door.pta")
        };
        let mut db = db(&backend, &hinge, &locked);
        let build = db.build("door", &Default::default());
        assert!(build.linked.is_none(), "{name} built");
        let d = build
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .unwrap_or_else(|| panic!("{name}: no error"));
        assert_eq!(d.file, file, "{name}");
        let at = LineIndex::new(&src).line_col(d.range.start);
        let token = &src[d.range.start as usize..d.range.end as usize];
        let fix = d.fixes.first().map(|f| f.title.as_str());
        eprintln!(
            "{name}: {}:{} `{token}` {} | {} | {:?}",
            at.line,
            at.col,
            d.message,
            d.help.as_deref().unwrap_or(""),
            fix
        );
        assert_eq!(at.line.to_string(), field(&expect, "line"), "{name}: line");
        assert_eq!(token, field(&expect, "token"), "{name}: token");
        assert_eq!(d.message, field(&expect, "message"), "{name}: message");
        assert_eq!(
            d.help.as_deref(),
            Some(field(&expect, "help").as_str()),
            "{name}: help"
        );
        assert_eq!(fix, Some(field(&expect, "fix").as_str()), "{name}: fix");
    }
}
