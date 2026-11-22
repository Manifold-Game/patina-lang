//! `internal fn` (the owner, 2026-11-21; `specs/internal-fn.md`): a function every
//! component of its own mod calls, and the host, and no other mod. It is off the
//! published surface but for its name, in a comment; a dependent that names it gets
//! P0230; a trait's function can't be one (P0429). With the engine's `internal_fns`
//! it is declared with its own mod as its only caller; without it, it isn't declared.
//! Without an engine each test passes without building.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_host::Value;
use patina_manifold::Backend;
use review_backend_support::*;

/// A provider: `tell` is its own, called by its other component on the same entity
/// and on another one; `count` anyone's.
const QUESTS: &str = "pub component Happenings {
    var told = 0

    internal fn tell(n: int) acts {
        told += n
    }

    pub fn count() -> int {
        return told
    }
}

component Book {
    needs happenings: Happenings

    on use(user: Entity) {
        happenings.tell(1)
        if let p: Entity with Happenings = user {
            p.Happenings.tell(2)
        }
    }
}
";

fn build_in(
    backend: &Arc<Backend>,
    module: &str,
    text: &str,
    surfaces: Vec<patina_sema::Interface>,
) -> (Db, Build) {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file(&format!("scripts/{module}.pta"), text.to_string());
    db.set_interfaces(surfaces);
    let b = db.build(module, &Default::default());
    (db, b)
}

fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn its_own_mod_calls_it_and_the_surface_names_it_only() {
    let Some(backend) = backend() else { return };
    let (mut db, b) = build_in(&backend, "quests", QUESTS, vec![]);
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let s = db.interface("quests");
    assert!(s.text.contains("    // internal fn tell\n"), "{}", s.text);
    assert!(!s.text.contains("fn tell("), "{}", s.text);
    assert!(s.text.contains("    pub fn count() -> int"), "{}", s.text);
}

#[test]
fn a_dependent_that_names_it_is_p0230() {
    let Some(backend) = backend() else { return };
    let (mut db, _) = build_in(&backend, "quests", QUESTS, vec![]);
    let surface = db.interface("quests");
    let (_, d) = build_in(
        &backend,
        "game",
        "component Forger {
    needs happenings: Happenings
    var seen = 0

    on use(user: Entity) {
        seen = happenings.count()
        happenings.tell(9)
    }
}
",
        vec![surface],
    );
    let e = errors(&d);
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!(e[0].0, "P0230");
    assert!(
        e[0].1.contains("`Happenings.tell` is internal to `quests`"),
        "{e:#?}"
    );
}

#[test]
fn a_private_fn_is_still_its_components_alone() {
    let Some(backend) = backend() else { return };
    let (_, b) = build_in(
        &backend,
        "quests",
        &QUESTS.replace("internal fn tell", "fn tell"),
        vec![],
    );
    let e: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(!e.is_empty());
    assert!(e.iter().all(|d| d.code == "P0214"), "{e:#?}");
    assert!(
        e.iter().any(|d| d
            .help
            .as_deref()
            .is_some_and(|h| h.contains("`internal fn`"))),
        "{e:#?}"
    );
}

#[test]
fn a_traits_function_cant_be_internal() {
    let Some(backend) = backend() else { return };
    let (_, b) = build_in(
        &backend,
        "quests",
        "pub trait Told {
    fn tell(n: int) acts
}

pub component Happenings: Told {
    var told = 0

    internal fn tell(n: int) acts {
        told += n
    }
}
",
        vec![],
    );
    let e = errors(&b);
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!(e[0].0, "P0429");
    assert!(e[0].1.contains("can't be `internal`"), "{e:#?}");
}

/// What `name`'s function declaration says of its callers: `None` when it isn't
/// declared, `Some(None)` open, `Some(Some(names))` limited.
fn callers_of(decls: &Value, name: &str) -> Option<Option<Vec<String>>> {
    // No function declared at all: the mod's declarations have no calls.
    let calls = match decls.field("calls")? {
        Value::Option(None) => return None,
        Value::Option(Some(calls)) => &**calls,
        calls => calls,
    };
    let f = items(at(calls, "functions"))
        .iter()
        .find(|f| text(at(f, "name")) == name)?;
    Some(match f.field("callers") {
        None | Some(Value::Option(None)) => None,
        Some(Value::Option(Some(list))) => {
            Some(items(list).iter().map(|n| text(n).to_string()).collect())
        }
        Some(other) => panic!("callers: {other:?}"),
    })
}

#[test]
fn it_is_declared_with_its_own_mod_as_its_caller_where_the_engine_reads_callers() {
    let Some(backend) = backend() else { return };
    let (_, b) = build_in(&backend, "quests", QUESTS, vec![]);
    let linked = b.linked.expect("it links");
    let decls = declared(&backend, &linked);
    assert_eq!(
        callers_of(&decls, "quests::Happenings.count"),
        Some(None),
        "a `pub fn` is open"
    );
    let tell = callers_of(&decls, "quests::Happenings.tell");
    if backend.reads_callers() {
        assert_eq!(tell, Some(Some(vec![])), "its own mod alone");
    } else {
        // An engine that can't hold the limit hears of no such function: no other
        // mod reaches it.
        assert_eq!(tell, None);
    }
}

/// One that waits is answered from a task, as a `pub fn` that waits is: the host
/// may call it.
#[test]
fn one_that_waits_is_served_as_a_pub_fn_is() {
    let Some(backend) = backend() else { return };
    let (_, b) = build_in(
        &backend,
        "quests",
        "pub component Happenings {
    var told = 0

    internal fn settle() {
        wait 1s
        told += 1
    }
}
",
        vec![],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let linked = b.linked.expect("it links");
    let decls = declared(&backend, &linked);
    let settle = callers_of(&decls, "quests::Happenings.settle");
    if backend.reads_callers() {
        assert_eq!(settle, Some(Some(vec![])));
    } else {
        assert_eq!(settle, None);
    }
}
