//! Proofs of decided rules of records (decision-proofs, unit r4/proofs-b): a struct
//! is synced as part of whatever holds it, a struct setting is declared as a record
//! of its fields, and a struct's function reads the whole value as `self`. Each mod
//! is built from strings against Manifold's real host bundle; fails without an
//! engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// A field kind as text: `{x: I64, y: I64}`.
fn kind(v: &Value) -> String {
    match v {
        Value::Variant(n, None) => n.clone(),
        Value::Variant(n, Some(inner)) if n == "Record" => {
            let fields: Vec<String> = items(inner)
                .iter()
                .map(|f| format!("{}: {}", text(at(f, "name")), kind(at(f, "kind"))))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Variant(n, Some(inner)) => format!("{n}({})", kind(inner)),
        other => format!("{other:?}"),
    }
}

fn fields(decls: &Value, local: &str) -> Vec<(String, String)> {
    schema_of(decls, local)
        .iter()
        .map(|(n, k)| (n.clone(), kind(k)))
        .collect()
}

const PILE: &str = "struct Pos {
    x: int
    y: int
}

component Pile {
    sync var best: Pos? = none
    var n = 0

    on use(other) {
        best = Pos(x: 3, y: 4)
        n = 1
    }
}
";

/// A struct var is synced as part of the component that holds it: the synced part
/// carries it as a record of its fields, by name, and no part of its own.
#[test]
fn a_struct_is_synced_as_a_record_of_its_fields_in_its_holders_part() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("pile.pta", PILE)]));
    let decls = declared(&backend, &linked);
    let public = fields(&decls, "pile--public");
    assert_eq!(public.len(), 1, "{public:?}");
    assert_eq!(public[0].0, "best");
    assert!(
        public[0].1.contains("{x: I64, y: I64}"),
        "the synced part holds the struct, field by field: {public:?}"
    );
}

const SELF: &str = "struct Pos {
    x: int
    y: int

    fn same(other: Pos) -> bool => self == other
    fn moved(by: int) -> Pos => Pos(x: self.x + by, y: y)
}

component Pile {
    var out = 0

    on use(other) {
        let p = Pos(x: 1, y: 2)
        if p.same(Pos(x: 1, y: 2)) { out += 1 }
        if !p.same(Pos(x: 2, y: 2)) { out += 10 }
        out += p.moved(4).x * 100
    }
}
";

/// A struct's function reads the whole value as `self`.
#[test]
fn a_structs_function_reads_the_whole_value_as_self() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("pile.pta", SELF)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("pile")), Bytes::default().int(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Pile", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("pile"))],
        Bytes::default().int(511).done()
    );
}

/// The build's errors, as (code, message).
fn errors(src: &str) -> Vec<(&'static str, String)> {
    let backend = backend().expect("an engine");
    let b = build(&backend, &[("p.pta", src)]);
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// `random` in a struct's function is a change, which a struct's function never
/// makes (H3); a struct can't hold itself, since it is carried as its fields.
#[test]
fn random_is_a_change_and_a_struct_cant_hold_itself() {
    let Some(_) = backend() else { return };
    let got = errors(
        "struct Roll {
    n: int

    fn r() -> int => random(in: 1..3)
}

component Pile { var n = 0 }
",
    );
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0491", "{got:?}");
    let got = errors("struct Chain {\n    next: Chain\n}\n\ncomponent Pile { var n = 0 }\n");
    assert!(!got.is_empty(), "a struct holding itself is refused");
}
