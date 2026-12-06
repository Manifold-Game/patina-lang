//! versioning-2: O5's compiler half, on the engine's E1 and E2 (bulk-18). An
//! `upgrade(old)` reads an enum by the case a release saved (`ScalarWire::Variant`)
//! and sets one by its case's name; reads a var another part of the component saved
//! (the engine merges every saved part's fields by name); and passes over values it
//! doesn't read, a `Variant` with values among them. An upgrade that reads an enum is
//! declared to read `Variant` (`UpgradeDecl.wire`). Built in a session against a
//! release (D09) and run on the scripted host with the engine's `UpgradeCall`. Fails
//! without an engine.

mod review_driver_support;

use patina_manifold::ManifoldLinked;
use std::collections::BTreeMap;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use patina_interp::{Machine, Val};
use patina_sema::{Assets, Severity};
use review_driver_support::{Session, backend};

type Files = BTreeMap<String, String>;

fn inline(text: &str) -> Files {
    [("scripts/sky.pta".to_string(), text.to_string())].into()
}

/// The release: an enum of three cases on the synced part, and a var on the server's.
const RELEASED: &str = "enum Weather { clear, drizzle, storm }

component Sky {
    sync var weather = Weather.clear
    sync var gusts = 0
    var depth = 0
}
";

/// The next: `drizzle` gone (its copies become `storm`), and `depth` moved to the synced
/// part, carried by the upgrade from the part that saved it.
const NEXT: &str = "enum Weather { clear, storm }

component Sky {
    sync var weather = Weather.clear
    sync var gusts = 0
    sync var depth = 0

    upgrade(old) {
        if let w = old.weather {
            if w == .drizzle { weather = .storm }
        }
        if let d = old.depth { depth = d + 1 }
    }
}
";

/// A session that published [`RELEASED`] and saved `next`: the draft's build.
fn drafted(next: &str) -> (Session, patina_db::Build) {
    let backend = backend().expect("an engine");
    let mut s = Session::new(&backend, "game", Assets::default());
    let b = s.publish(&inline(RELEASED));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    let b = s.save(&inline(next));
    (s, b)
}

// ---- the engine's `UpgradeCall`, in postcard ------------------------------------------

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn text_into(s: &str, out: &mut Vec<u8>) {
    varint(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

/// `ScalarWire::I64`.
fn int(n: i64) -> Vec<u8> {
    let mut v = vec![1];
    varint(((n << 1) ^ (n >> 63)) as u64, &mut v);
    v
}

/// `ScalarWire::Str`.
fn string(s: &str) -> Vec<u8> {
    let mut v = vec![4];
    text_into(s, &mut v);
    v
}

/// `ScalarWire::Variant`: a case and its values by name.
fn case(name: &str, fields: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut v = vec![9];
    text_into(name, &mut v);
    varint(fields.len() as u64, &mut v);
    for (f, x) in fields {
        text_into(f, &mut v);
        v.extend_from_slice(x);
    }
    v
}

/// An `UpgradeCall` for part `part`, from version 1 to 2, with `old`.
fn call(part: &str, old: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut v = Vec::new();
    text_into(part, &mut v);
    varint(1, &mut v);
    varint(2, &mut v);
    varint(old.len() as u64, &mut v);
    for (name, x) in old {
        text_into(name, &mut v);
        v.extend_from_slice(x);
    }
    v
}

/// `UpgradeAnswer::Set` of `set`, each name and its `ScalarWire`.
fn answer(set: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut v = vec![0];
    varint(set.len() as u64, &mut v);
    for (name, x) in set {
        text_into(name, &mut v);
        v.extend_from_slice(x);
    }
    v
}

/// The upgrade of `Sky`, called as the engine calls it, and what it answers.
fn upgraded(linked: &patina_manifold::Linked, bytes: &[u8]) -> Vec<u8> {
    const AT: u32 = 3 << 20;
    let mut m = Machine::new(&linked.pir, Scripted::new());
    m.mem.ensure(AT + bytes.len() as u32 + 8);
    m.mem.write(AT, bytes).unwrap();
    let out = m
        .call(
            "patina.upgrade.Sky",
            &[Val::I32(AT as i32), Val::I32(bytes.len() as i32)],
        )
        .unwrap();
    let (p, n) = (out[0].i32() as u32, out[1].i32() as u32);
    m.mem.read(p, n).unwrap().to_vec()
}

const PUBLIC: &str = "game:sky--public";

// ---- reading and setting an enum, and a var another part saved ----------------------

#[test]
fn an_upgrade_reads_a_saved_case_and_another_parts_var_and_sets_them() {
    let Some(_) = backend() else { return };
    let (s, b) = drafted(NEXT);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{:#?}", s.rendered(&b));
    // `depth` moved parts, and the upgrade carries it: no "starts again".
    assert!(
        !b.diagnostics.iter().any(|d| d.code == "P0971"),
        "{:#?}",
        s.rendered(&b)
    );
    let linked = b.linked.expect("the draft links");
    // The engine gives this part's fields, then every other part's (E1).
    let got = upgraded(
        &linked,
        &call(
            PUBLIC,
            &[
                ("weather", case("drizzle", &[])),
                ("gusts", int(3)),
                ("depth", int(4)),
            ],
        ),
    );
    assert_eq!(
        got,
        answer(&[("weather", string("storm")), ("depth", int(5))]),
        "`drizzle` became `storm`, and the server's `depth` came over"
    );
}

#[test]
fn a_case_the_release_didnt_have_reads_as_missing() {
    let Some(_) = backend() else { return };
    let (_, b) = drafted(NEXT);
    let linked = b.linked.expect("the draft links");
    let got = upgraded(
        &linked,
        &call(PUBLIC, &[("weather", case("fog", &[])), ("depth", int(4))]),
    );
    assert_eq!(got, answer(&[("depth", int(5))]));
}

#[test]
fn values_it_doesnt_read_are_passed_over_a_variants_values_too() {
    let Some(_) = backend() else { return };
    let (_, b) = drafted(NEXT);
    let linked = b.linked.expect("the draft links");
    let got = upgraded(
        &linked,
        &call(
            PUBLIC,
            &[
                (
                    "mood",
                    case("calm", &[("level", int(3)), ("why", string("rain"))]),
                ),
                ("weather", string("drizzle")),
                ("depth", int(4)),
            ],
        ),
    );
    assert_eq!(
        got,
        answer(&[("weather", string("storm")), ("depth", int(5))]),
        "a case also comes as its name alone"
    );
}

// ---- the declaration -------------------------------------------------------------

/// `value.name`, an `Option` looked through on both sides.
fn field<'v>(value: &'v Value, name: &str) -> &'v Value {
    let through = |v: &'v Value| match v {
        Value::Option(Some(inner)) => &**inner,
        v => v,
    };
    let v = through(value);
    through(
        v.field(name)
            .unwrap_or_else(|| panic!("no `{name}` in {v:?}")),
    )
}

/// Each upgrade declared: its part and whether it reads `Variant`.
fn upgrade_wires(
    backend: &patina_manifold::Backend,
    linked: &patina_manifold::Linked,
) -> Vec<(String, String)> {
    let schemas = &backend.bundle.schemas;
    let decls = patina_host::value::decode(
        schemas,
        &schemas.payloads["mod-declarations"].shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode");
    let Value::List(ups) = field(field(&decls, "script"), "upgrades") else {
        panic!("a list of upgrades: {decls:?}")
    };
    ups.iter()
        .map(|u| {
            let wire = match field(u, "wire") {
                Value::Variant(n, _) => n.clone(),
                other => format!("{other:?}"),
            };
            let Value::Str(part) = field(u, "component") else {
                panic!("a part's name: {u:?}")
            };
            (part.clone(), wire)
        })
        .collect()
}

#[test]
fn an_upgrade_that_reads_an_enum_is_declared_to_read_variant() {
    let Some(backend) = backend() else { return };
    let (_, b) = drafted(NEXT);
    let linked = b.linked.expect("the draft links");
    let mut wires = upgrade_wires(&backend, &linked);
    wires.sort();
    assert_eq!(
        wires,
        [
            ("sky".to_string(), "Variants".to_string()),
            (
                PUBLIC.trim_start_matches("game:").to_string(),
                "Variants".to_string()
            ),
        ]
    );
    // One that reads no enum: the default, as before.
    let plain = NEXT.replace(
        "        if let w = old.weather {\n            if w == .drizzle { weather = .storm }\n        }\n",
        "",
    );
    let (_, b) = drafted(&plain);
    let linked = b.linked.expect("the draft links");
    let wires = upgrade_wires(&backend, &linked);
    assert_eq!(wires.len(), 2, "{wires:?}");
    assert!(wires.iter().all(|(_, w)| w == "Scalars"), "{wires:?}");
    // Declared so, it is given an enum as `Other`, which it passes over.
    let got = upgraded(
        &linked,
        &call(PUBLIC, &[("weather", vec![8]), ("depth", int(4))]),
    );
    assert_eq!(got, answer(&[("depth", int(5))]));
}

// ---- the types and the checks --------------------------------------------------------

#[test]
fn an_enum_whose_cases_didnt_change_is_read_as_itself() {
    let Some(_) = backend() else { return };
    let same = NEXT
        .replace("enum Weather { clear, storm }", "enum Weather { clear, drizzle, storm }")
        .replace(
            "        if let w = old.weather {\n            if w == .drizzle { weather = .storm }\n        }\n",
            "        weather = old.weather ?? .clear\n",
        );
    let (s, b) = drafted(&same);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{:#?}", s.rendered(&b));
}

#[test]
fn a_saved_case_isnt_todays_type_when_the_cases_changed() {
    let Some(_) = backend() else { return };
    let mixed = NEXT.replace(
        "        if let w = old.weather {\n            if w == .drizzle { weather = .storm }\n        }\n",
        "        weather = old.weather ?? .clear\n",
    );
    let (s, b) = drafted(&mixed);
    let e = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .unwrap_or_else(|| panic!("an error: {:#?}", s.rendered(&b)));
    assert!(
        e.message.contains("Weather as saved"),
        "the saved enum is a type of its own: {}",
        e.message
    );
}

#[test]
fn a_moved_var_the_upgrade_doesnt_set_starts_again_and_says_how_to_carry_it() {
    let Some(_) = backend() else { return };
    let unset = NEXT.replace("        if let d = old.depth { depth = d + 1 }\n", "");
    let (s, b) = drafted(&unset);
    let warned: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0971" && d.severity == Severity::Warning)
        .collect();
    assert_eq!(warned.len(), 1, "{:#?}", s.rendered(&b));
    assert_eq!(
        warned[0].message,
        "`depth` moves to another audience, so every copy starts it again at its starting value"
    );
    assert_eq!(
        warned[0].help.as_deref(),
        Some(
            "each audience is saved apart (O5); to carry it over, add `upgrade(old) { if let before = old.depth { depth = before } }`"
        )
    );
}
