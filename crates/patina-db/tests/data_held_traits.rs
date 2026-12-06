//! R9-1 (the owner's decision, 2026-12-05): a library's `pub` trait named as the type
//! of a `pub data` field is a value trait that dependents' structs offer (the
//! questbook's `CoinReward` pattern), though no struct of the library offers it.
//!
//! - the library's schema names the field `Trait("Tool")` and declares the trait, so
//!   the engine reads a dependent's struct there, where it once wrote `String`;
//! - the library's code decodes the field and calls the trait's function through it,
//!   on any struct the host gives (a dependent's, through `calls.call-struct`);
//! - a dependent's data file holds its own struct offering the trait, checked like
//!   the library's own, and its schema offers the trait by the library's namespace;
//! - a mod that depends on the library and offers nothing reads the field as the
//!   trait's value too;
//! - a trait that is no value and a data file still holds (not `pub`, held by a kind
//!   that isn't `pub`, or offered by components alone) is P0632, never a silent string.
//!
//! Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::Interface;
use review_backend_support::*;

/// The library: the trait, a kind of data whose field holds it, and a component that
/// calls each job's tool. No struct of its offers `Tool`.
const LIBRARY: &str = "pub trait Tool {
    fn work(depth: int) -> int
}

pub data Job in \"jobs/\"

pub struct Job {
    id: string
    tool: Tool
    more: [Tool] = []
}

component Foreman {
    sync var dug = 0

    on use(user: Entity) {
        for j in data.all(Job) {
            dug += j.tool.work(depth: 2)
        }
    }
}
";

/// The dependent: its own struct offering the library's trait, and a job of it.
const SPADE: &str = "pub struct Spade: Tool {
    strength: int = 1

    fn work(depth: int) -> int => strength * depth
}

component Shed {
    var n = 0
}
";

const DIG: &str = "Job(id: \"game:dig\", tool: Spade(strength: 3), more: [Spade()])\n";

/// The library, built as `tools` keyed in `tools`.
fn library(backend: &Arc<Backend>, scripts: &str) -> (Build, Interface) {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_namespace(Some("tools".to_string()));
    db.set_file("scripts/tools.pta", scripts.to_string());
    let b = db.build("tools", &Default::default());
    (b, db.interface("tools"))
}

/// The game of `scripts` and `data` (path under `data/`, text), against the library.
fn game(backend: &Arc<Backend>, surface: Interface, scripts: &str, data: &[(&str, &str)]) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_verify(true);
    db.set_assets(assets());
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/farm.pta", scripts.to_string());
    for (path, text) in data {
        db.set_data(path, text.to_string());
    }
    db.build(MOD, &Default::default())
}

/// Each error as (its file, code, message).
fn errors(b: &Build) -> Vec<(String, &'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.file.clone(), d.code, d.message.clone()))
        .collect()
}

fn schema(linked: &patina_manifold::Linked) -> String {
    linked
        .data_files
        .iter()
        .find(|(p, _)| p == "data/declarations/data_kinds.ron")
        .map(|(_, s)| s.clone())
        .expect("the schema is written")
}

/// The library builds with no struct offering its trait, and its schema names each
/// field of it the trait, declared, where it once wrote a string. Its code calls the
/// trait's function through the field, which reaches a dependent's struct through the
/// host.
#[test]
fn a_librarys_pub_trait_in_its_pub_data_is_a_value_no_struct_of_its_offers() {
    let Some(backend) = backend() else { return };
    let (b, _) = library(&backend, LIBRARY);
    assert_eq!(errors(&b), []);
    let linked = linked(b);
    let schema = schema(&linked);
    for line in [
        "(name: \"tool\", ty: Trait(\"Tool\")),",
        "(name: \"more\", ty: List(Trait(\"Tool\")), default: Some(\"[]\")),",
        "Trait(name: \"Tool\"),",
    ] {
        assert!(schema.contains(line), "{line}\n---\n{schema}");
    }
    assert!(!schema.contains("ty: String"), "{schema}");
    if backend.bundle.description.features.get("data_delimited") == Some(&true) {
        let names: Vec<&str> = linked
            .pir
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert!(
            names
                .iter()
                .any(|n| n.starts_with(patina_ir::DATA_CALL_STRUCT)),
            "the library calls a dependent's struct through the host: {names:?}"
        );
    }
}

/// A dependent's job holds its own struct offering the library's trait: checked
/// against the library's structs as the library's own data is, and its schema
/// offers the trait by the library's namespace, as the engine reads the library's
/// kind. A struct that doesn't offer it is still P0614.
#[test]
fn a_dependents_data_holds_its_struct_in_the_librarys_trait_field() {
    let Some(backend) = backend() else { return };
    let (_, surface) = library(&backend, LIBRARY);
    assert!(
        surface.text.contains("pub trait Tool {"),
        "{}",
        surface.text
    );
    let b = game(&backend, surface.clone(), SPADE, &[("jobs/dig.ron", DIG)]);
    assert_eq!(errors(&b), []);
    let schema = schema(&linked(b));
    assert!(
        schema.contains("Struct(name: \"Spade\", offers: [\"tools::Tool\"], fields: ["),
        "{schema}"
    );
    let wrong = format!("{SPADE}\nstruct Rake {{\n    n: int = 0\n}}\n");
    let b = game(
        &backend,
        surface,
        &wrong,
        &[("jobs/dig.ron", "Job(id: \"game:dig\", tool: Rake())")],
    );
    assert_eq!(
        errors(&b),
        [(
            "data/jobs/dig.ron".to_string(),
            "P0614",
            "`Rake` doesn't offer `Tool`".to_string()
        )]
    );
}

/// A mod that depends on the library and offers nothing holds the library's trait
/// as a value too: its own kind of data, which only it writes, may hold one (no
/// P0632), named in its schema by the library's namespace.
#[test]
fn a_mod_that_offers_nothing_holds_the_librarys_trait_as_a_value() {
    let Some(backend) = backend() else { return };
    let (_, surface) = library(&backend, LIBRARY);
    let reader = "data Kit in \"kits/\"

struct Kit {
    id: string
    tools: [Tool] = []
}

component Tally {
    sync var total = 0

    on use(user: Entity) {
        for k in data.all(Kit) {
            for t in k.tools {
                total += t.work(depth: 1)
            }
        }
    }
}
";
    let b = game(
        &backend,
        surface,
        reader,
        &[("kits/empty.ron", "Kit(id: \"game:empty\")")],
    );
    assert_eq!(errors(&b), []);
    let schema = schema(&linked(b));
    assert!(
        schema.contains(
            "(name: \"tools\", ty: List(Trait(\"tools::Tool\")), default: Some(\"[]\")),"
        ),
        "{schema}"
    );
}

/// A trait no struct offers is a thing found in the world, which no data file can
/// hold: a field of one in a kind of data is P0632 at the field, where the schema once
/// got a string. A kind that isn't `pub` (only this mod writes its files), a trait
/// that isn't `pub` held through a struct a record holds, and a trait components
/// alone offer, are each one; a `pub` struct's field of a trait that isn't `pub` is
/// P0417 alone, whose fix makes the trait a value.
#[test]
fn a_trait_no_struct_can_offer_in_a_kind_of_data_is_p0632() {
    let Some(backend) = backend() else { return };
    let code = |scripts: &str| {
        let (b, _) = library(&backend, scripts);
        let mut got: Vec<(&'static str, String)> = errors(&b)
            .into_iter()
            .map(|(_, code, message)| (code, message))
            .collect();
        got.sort();
        got.dedup();
        got
    };
    let held = |field: &str| {
        (
            "P0632",
            format!(
                "`{field}` holds a `Tool`, which no struct offers: a data file can't write a thing found in the world"
            ),
        )
    };
    // Held by a kind only this mod writes.
    let own = LIBRARY.replace("pub data Job", "data Job");
    assert_eq!(code(&own), [held("more"), held("tool")]);
    // Not `pub`, in a `pub` struct: P0417 says so.
    let private = LIBRARY.replace("pub trait Tool", "trait Tool");
    assert_eq!(
        code(&private),
        [(
            "P0417",
            "`Job` is `pub`, and `Tool` isn't: another mod couldn't say what it holds".to_string()
        )]
    );
    // Not `pub`, through a struct a record holds.
    let nested = "trait Tool {
    fn work(depth: int) -> int
}

data Crew in \"crews/\"

struct Crew {
    id: string
    hands: [Hand] = []
}

struct Hand {
    tool: Tool
}
";
    assert_eq!(code(nested), [held("tool")]);
    // Offered by a component alone: a thing, which a data file can't write.
    let things = "pub trait Tool {
    fn work(depth: int) -> int
}

component Drill: Tool {
    fn work(depth: int) -> int => depth
}

data Job in \"jobs/\"

struct Job {
    id: string
    tool: Tool
}
";
    assert_eq!(code(things), [held("tool")]);
    // Offered by a struct of the mod's: a value, as before.
    let offered = format!(
        "{own}
struct Hands: Tool {{
    fn work(depth: int) -> int => depth
}}
"
    );
    assert_eq!(code(&offered), []);
}
