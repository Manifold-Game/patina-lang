use super::*;
use crate::schema::{Field, Variant};

fn schemas() -> Schemas {
    let mut s = Schemas::default();
    s.types.insert(
        "Ref".into(),
        TypeDef::Struct(vec![
            Field {
                name: "entity".into(),
                ty: Ty::Prim(Prim::U64),
            },
            Field {
                name: "id".into(),
                ty: Ty::Prim(Prim::U64),
            },
        ]),
    );
    s.types.insert(
        "Ev".into(),
        TypeDef::Enum(vec![
            Variant {
                name: "None".into(),
                index: 0,
                payload: Payload::Unit,
            },
            Variant {
                name: "Hit".into(),
                index: 9,
                payload: Payload::Struct(vec![
                    Field {
                        name: "target".into(),
                        ty: Ty::Ref("Ref".into()),
                    },
                    Field {
                        name: "n".into(),
                        ty: Ty::Prim(Prim::I64),
                    },
                    Field {
                        name: "peer".into(),
                        ty: Ty::Option(Box::new(Ty::Prim(Prim::U64))),
                    },
                ]),
            },
        ]),
    );
    s
}

#[test]
fn round_trip_with_defaults() {
    let s = schemas();
    let v = Value::variant(
        "Hit",
        Value::record([
            ("target", Value::record([("entity", Value::Uint(300))])),
            ("n", Value::Int(-2)),
        ]),
    );
    let bytes = encode(&s, &Ty::Ref("Ev".into()), &v).unwrap();
    // 9, target {300 = ac 02, id 0}, n -2 = zigzag 3, peer none.
    assert_eq!(bytes, vec![9, 0xac, 0x02, 0, 3, 0]);
    let back = decode(&s, &Ty::Ref("Ev".into()), &bytes).unwrap();
    assert_eq!(back.field("x"), None);
    let Value::Variant(name, Some(payload)) = back else {
        panic!()
    };
    assert_eq!(name, "Hit");
    assert_eq!(payload.field("n"), Some(&Value::Int(-2)));
}

#[test]
fn unknown_fields_are_refused() {
    let s = schemas();
    let v = Value::record([("entity", Value::Uint(1)), ("wrong", Value::Uint(2))]);
    assert!(
        encode(&s, &Ty::Ref("Ref".into()), &v)
            .unwrap_err()
            .contains("no field")
    );
}
