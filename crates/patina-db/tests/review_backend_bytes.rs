//! Bytes and answers the generated code does not have a rule for (review finding
//! BK11): a part shorter than its declared fields, an error case the compiler's
//! host description lacks, a field name a payload's schema lacks. Each fails with
//! a reason; none is read as if it were fine. Skipped when no engine is linked.

mod review_backend_support;

use patina_host::Value;
use patina_host::schema::{Payload, Ty, TypeDef};
use patina_interp::Trap;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const POST: (u64, u64) = (4, 40);
const USER: (u64, u64) = (5, 50);

fn failed_saying(out: Result<(), Trap>, host: &Scripted, says: &str) {
    assert!(
        matches!(out, Err(Trap::Unreachable { .. })),
        "the run should fail, but: {out:?}"
    );
    let why = host.failing.last().expect("a reason was given");
    assert!(why.contains(says), "the reason `{why}` should say `{says}`");
}

/// A part's decoder never looked at how many bytes the host gave: a part shorter
/// than its fields was read on into whatever followed, and the run went on with
/// those values.
#[test]
fn bk11_a_part_shorter_than_its_fields_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "pair.pta",
            "component Pair {
    sync var first = 0
    sync var second = 0
    sync var label = \"\"
    on use(other) { first += 1 }
}
",
        )],
    ));
    // The control: all three fields.
    let mut h = Scripted::new();
    h.parts.insert((POST.0, part("pair")), vec![]);
    h.parts.insert(
        (POST.0, part("pair--public")),
        Bytes::default().int(1).int(2).text("ab").done(),
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("Pair", "use", POST, USER).unwrap();

    // One field of three, then a text whose length runs past the end.
    for short in [
        Bytes::default().int(1).done(),
        Bytes::default().int(1).int(2).uint(200).done(),
    ] {
        let mut h = Scripted::new();
        h.parts.insert((POST.0, part("pair")), vec![]);
        h.parts.insert((POST.0, part("pair--public")), short);
        let mut run = Run::new(&linked, h);
        let out = run.dispatch("Pair", "use", POST, USER);
        failed_saying(out, run.host(), "shorter");
        assert!(run.host().writes.is_empty());
    }
}

/// An amount call's error case the compiler has no words for was read as success.
#[test]
fn bk11_an_amount_error_with_no_rule_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "till.pta",
            "pub amount Coins

component Till {
    sync(owner) var balance: Coins = Coins.zero
    on use(other) {
        balance.merge(Coins.mint(5, reason: \"found\"))
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.parts.insert((POST.0, part("till")), vec![]);
    h.parts.insert(
        (POST.0, part("till--owner")),
        Bytes::default().uint(0).done(),
    );
    // An error whose case is none this compiler's host description has.
    h.on("manifold:item/amounts#mint", |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u64(rp, 0);
        cx.u64(rp + 8, 0);
        cx.u8(rp, 1);
        cx.u8(rp + 4, 250);
        cx.u8(rp + 8, 250);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Till", "use", POST, USER);
    failed_saying(out, run.host(), "amount");
}

/// A payload's struct variant silently ignored a field name its schema lacks, so
/// a renamed field would have encoded as its default.
#[test]
fn bk11_a_variants_unknown_field_is_an_error() {
    let Some(backend) = backend() else { return };
    let schemas = &backend.bundle.schemas;
    // Any enum with a variant that carries named fields.
    let (name, variant, field) = schemas
        .types
        .iter()
        .find_map(|(name, def)| match def {
            TypeDef::Enum(variants) => variants.iter().find_map(|v| match &v.payload {
                Payload::Struct(fields) if !fields.is_empty() => {
                    Some((name.clone(), v.name.clone(), fields[0].name.clone()))
                }
                _ => None,
            }),
            _ => None,
        })
        .expect("the contract has an enum with a struct variant");
    let ty = Ty::Ref(name.clone());
    let good = Value::variant(&variant, Value::Struct(vec![]));
    assert!(patina_host::value::encode(schemas, &ty, &good).is_ok());
    let misspelt = Value::variant(
        &variant,
        Value::Struct(vec![(format!("{field}_x"), Value::Uint(0))]),
    );
    let err = patina_host::value::encode(schemas, &ty, &misspelt)
        .expect_err("a field the variant lacks is an error");
    assert!(err.contains(&format!("{field}_x")), "{err}");
}
