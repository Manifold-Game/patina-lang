//! The strings of the standard library [C02], compiled: the probe mod's
//! `strings.pta` built through every stage against Manifold's real host bundle,
//! its core module validated, and its use run on the scripted host as the engine
//! would run it. And what a module carries of the runtime's string functions: the
//! ones its code calls, and none for a mod that asks a string nothing new. Fails
//! without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn script() -> String {
    read("tests/mods/patina-probes/scripts/strings.pta")
}

/// The runtime's string functions a linked module holds, sorted.
fn string_fns(linked: &patina_manifold::Linked) -> Vec<String> {
    let mut v: Vec<String> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.clone())
        .filter(|n| n.starts_with("patina.rt.str_") && n != patina_ir::runtime::STR_EQ)
        .collect();
    v.sort();
    v
}

#[test]
fn every_operation_runs_compiled() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("strings.pta", &script())]));
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, false);
    let mut run = Run::new(&linked, h);
    run.dispatch("Strings", "use", (4, 40), (5, 50)).unwrap();
    let mut want = Bytes::default();
    for n in [6, 1, 1, 1, 11, 1111, 33, 22, 6, 111, 1] {
        want = want.int(n);
    }
    assert_eq!(
        run.host().parts[&(4, part("strings--public"))],
        want.done(),
        "each operation's result, in the order of the vars"
    );
    // A slice of the key, upper-cased into a new string, kept in a var.
    assert_eq!(
        run.host().parts[&(4, part("strings"))],
        Bytes::default().text("SEEDS").done()
    );
    // Every function it asks of the runtime, and no other.
    use patina_ir::strings as s;
    let mut all = vec![
        s::CASE,
        s::FIND,
        s::FIRST,
        s::LAST,
        s::LENGTH,
        s::SPLIT,
        s::TRIM,
    ];
    all.sort();
    assert_eq!(string_fns(&linked), all);
}

/// Nothing unused costs a byte: a mod that asks a string only rung 13's
/// `starts_with` and `after`, or the new `ends_with` and `before` (lowered in place),
/// carries none of the runtime's string functions; one that asks `length` carries
/// that one alone.
#[test]
fn a_mod_carries_only_the_string_functions_it_calls() {
    let Some(backend) = backend() else { return };
    let prefixes = "component Keys {
    var n = 0
    on use(other) {
        let key: string = \"a/{n}\"
        if key.starts_with(\"a/\") { n += 1 }
        if let rest = key.after(\"a/\") { n += 1 }
        if key.ends_with(\"0\") { n += 1 }
        if let rest = key.before(\"0\") { n += 1 }
    }
}
";
    let none = linked(build(&backend, &[("keys.pta", prefixes)]));
    assert!(string_fns(&none).is_empty(), "{:?}", string_fns(&none));
    let one = prefixes.replace("if key.ends_with(\"0\") { n += 1 }", "n += key.length");
    let length = linked(build(&backend, &[("keys.pta", &one)]));
    assert_eq!(string_fns(&length), [patina_ir::strings::LENGTH]);
}
