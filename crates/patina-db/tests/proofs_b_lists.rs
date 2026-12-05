//! Proofs of decided rules of lists (decision-proofs, unit r4/proofs-b): a `let`
//! list of bools is a setting, a list kept in a var holds at most 65,536 items, and
//! `upgrade(old)` can't read an older list, map or thing var, and says so. Each mod
//! is built from strings against Manifold's real host bundle; fails without an
//! engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const FLAGS: &str = "component Flags {
    let open = [true, false, true]
    var seen = 0

    on use(other) {
        if open.contains(false) { seen += 1 }
        seen += open.count * 10
    }
}
";

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// A `let` list of bools is declared as a list of bools, its items written out, and
/// read into the run: from the declaration, or from what the entity holds.
#[test]
fn a_let_list_of_bools_is_a_setting() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("flags.pta", FLAGS)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "flags--settings");
    assert_eq!(schema.len(), 1, "{schema:?}");
    assert!(
        matches!(&schema[0].1, Value::Variant(n, Some(inner))
            if n == "List" && matches!(&**inner, Value::Variant(b, None) if b == "Bool")),
        "{schema:?}"
    );
    assert_eq!(
        default_of(&decls, "flags--settings"),
        Bytes::default().uint(3).byte(1).byte(0).byte(1).done()
    );
    // The declared items.
    let mut h = Scripted::new();
    h.parts.insert((4, part("flags")), seen(0));
    let mut run = Run::new(&linked, h);
    run.dispatch("Flags", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(4, part("flags"))], seen(31));
    // The entity's own: an override replaces the whole list.
    let mut h = Scripted::new();
    h.parts.insert((4, part("flags")), seen(0));
    h.parts.insert(
        (4, part("flags--settings")),
        Bytes::default().uint(1).byte(1).done(),
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("Flags", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(4, part("flags"))], seen(10));
}

const LONG: &str = "component Long {
    var xs: [int] = []
    var n = 0

    on use(other) {
        var i = 0
        while i < n {
            xs.add(i)
            i += 1
        }
    }
}
";

/// A list kept in a var holds at most 65,536 items: a run that leaves one longer
/// fails, in words naming the var, and keeps nothing.
#[test]
fn a_kept_list_holds_at_most_65536_items() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("long.pta", LONG)]));
    for (n, fits) in [(65_536i64, true), (65_537, false)] {
        let mut h = Scripted::new();
        let start = Bytes::default().uint(0).int(n).done();
        h.parts.insert((4, part("long")), start.clone());
        let mut run = Run::new(&linked, h);
        let got = run.dispatch("Long", "use", (4, 40), (5, 50));
        if fits {
            got.unwrap();
            let after = &run.host().parts[&(4, part("long"))];
            assert_ne!(after, &start, "65,536 are kept");
        } else {
            assert!(got.is_err(), "{n} fails the run");
            let why = run.host().failing.last().expect("a reason is given");
            assert!(why.contains("`xs` holds more than 65,536 items"), "{why}");
            assert_eq!(run.host().parts[&(4, part("long"))], start, "nothing kept");
        }
    }
}

/// `upgrade(old)` can't read an older list, map or thing var: the build says so in
/// words naming the var.
#[test]
fn an_upgrade_cant_read_an_older_list_map_or_thing_var() {
    let Some(backend) = backend() else { return };
    for (decl, read) in [
        ("var xs: [int] = []", "total = old.xs.count"),
        ("var m: [int: int] = [:]", "total = old.m.count"),
        ("var t: Entity? = none", "if let e = old.t { total = 1 }"),
    ] {
        let var = decl
            .trim_start_matches("var ")
            .split(':')
            .next()
            .unwrap()
            .to_string();
        let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file(
            "scripts/keep.pta",
            format!("component Keep {{\n    {decl}\n    on use(other) {{ }}\n}}\n"),
        );
        let first = db.build(MOD, &Default::default());
        assert!(!first.has_errors(), "{decl}: {:?}", first.diagnostics);
        db.set_file(
            "scripts/keep.pta",
            format!(
                "component Keep {{\n    {decl}\n    var total = 0\n    upgrade(old) {{\n        {read}\n    }}\n    on use(other) {{ }}\n}}\n"
            ),
        );
        let second = db.build(MOD, &first.ledger);
        let errors: Vec<_> = second
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.message.clone())
            .collect();
        assert_eq!(errors.len(), 1, "{decl}: {errors:?}");
        assert!(
            errors[0].contains(&format!("`{var}`")),
            "{decl}: {errors:?}"
        );
    }
}
