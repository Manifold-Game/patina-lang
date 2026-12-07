//! `#[derive(Wire, Spell)]` over the shapes a Rust type takes: declaration order,
//! generics, tuple and unit forms, renames, and the plain enum's niche.

use patina_wire::{Error, Spell, Wire, from_bytes, to_bytes};
use patina_wire_derive::{Spell, Wire};

#[derive(Wire, Spell, Debug, PartialEq)]
#[wire(rename = "Pair")]
struct Both<T> {
    first: T,
    #[wire(rename = "second")]
    r#type: Option<T>,
}

#[derive(Wire, Debug, PartialEq)]
struct Tuple(i64, bool);

#[derive(Wire, Spell, Debug, PartialEq)]
struct Empty;

#[derive(Wire, Spell, Debug, PartialEq)]
enum Shape {
    Dot,
    Circle {
        radius: f64,
    },
    #[wire(rename = "box")]
    Rect {
        w: f64,
        h: f64,
    },
}

#[derive(Wire, Debug, PartialEq)]
enum Unnamed {
    One(i64),
    Two(i64, String),
}

/// Discriminants say nothing: a case is its position.
#[derive(Wire, Spell, Debug, PartialEq, Clone, Copy)]
enum Level {
    HTTPError = 7,
    Low2High = 3,
}

#[derive(Wire, Debug, PartialEq)]
enum Never {}

#[test]
fn generic_struct_in_order() {
    let v = Both {
        first: 1i64,
        r#type: Some(-1),
    };
    assert_eq!(to_bytes(&v), [0x02, 0x01, 0x01]);
    assert_eq!(from_bytes(&[0x02, 0x01, 0x01]), Ok(v));
    assert_eq!(
        <Both<i64>>::spelling(),
        "struct Pair{first:int,second:int?}"
    );
}

#[test]
fn tuple_and_unit_structs() {
    assert_eq!(to_bytes(&Tuple(-1, true)), [0x01, 0x01]);
    assert_eq!(from_bytes(&[0x01, 0x01]), Ok(Tuple(-1, true)));
    assert_eq!(to_bytes(&Empty), [] as [u8; 0]);
    assert_eq!(Empty::spelling(), "struct Empty{}");
}

#[test]
fn enums_with_values() {
    let rect = Shape::Rect { w: 1.0, h: 2.0 };
    let bytes = to_bytes(&rect);
    assert_eq!(bytes[0], 0x02);
    assert_eq!(bytes.len(), 17);
    assert_eq!(from_bytes(&bytes), Ok(rect));
    assert_eq!(
        Shape::spelling(),
        "enum Shape{dot(),circle(radius:float),box(w:float,h:float)}"
    );
    let two = Unnamed::Two(3, "x".into());
    assert_eq!(to_bytes(&two), [0x01, 0x06, 0x01, b'x']);
    assert_eq!(from_bytes(&[0x00, 0x06]), Ok(Unnamed::One(3)));
    // An enum with values has no niche: its `T?` is tagged.
    assert_eq!(to_bytes(&Some(Shape::Dot)), [0x01, 0x00]);
}

#[test]
fn plain_enum_position_and_niche() {
    assert_eq!(to_bytes(&Level::HTTPError), [0x00]);
    assert_eq!(to_bytes(&Level::Low2High), [0x01]);
    assert_eq!(Level::spelling(), "enum Level{http_error,low2_high}");
    assert_eq!(to_bytes(&Some(Level::Low2High)), [0x01]);
    assert_eq!(
        from_bytes::<Option<Level>>(&[0x00]),
        Ok(Some(Level::HTTPError))
    );
    assert_eq!(
        from_bytes::<Option<Level>>(&[0xff, 0xff, 0xff, 0xff, 0x0f]),
        Ok(None)
    );
    assert_eq!(
        from_bytes::<Option<Level>>(&[0x02]),
        Err(Error::UnknownCase(2))
    );
}

#[test]
fn an_empty_enum_reads_nothing() {
    assert_eq!(from_bytes::<Never>(&[0x00]), Err(Error::UnknownCase(0)));
}

#[test]
fn optionals_nest_tagged() {
    let v: Option<Option<Level>> = Some(None);
    assert_eq!(to_bytes(&v), [0x01, 0xff, 0xff, 0xff, 0xff, 0x0f]);
    assert_eq!(from_bytes(&to_bytes(&v)), Ok(v));
}

/// The trait is usable by hand too, from the writer's primitives.
#[test]
fn by_hand() {
    struct Celsius(f64);
    impl Wire for Celsius {
        fn encode(&self, w: &mut patina_wire::Writer) {
            w.float(self.0);
        }
        fn decode(r: &mut patina_wire::Reader<'_>) -> Result<Self, Error> {
            r.float().map(Celsius)
        }
    }
    let bytes = to_bytes(&vec![Celsius(1.5)]);
    assert_eq!(bytes, [0x01, 0, 0, 0, 0, 0, 0, 0xf8, 0x3f]);
    let back: Vec<Celsius> = from_bytes(&bytes).unwrap();
    assert_eq!(back[0].0, 1.5);
}
