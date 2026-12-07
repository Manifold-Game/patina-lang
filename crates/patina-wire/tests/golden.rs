//! One pinned byte vector per row of the specification
//! (`docs/reference/value-encoding.md`), the same vectors the page shows. A change
//! to any of them is a change to `patina-wire 1`: it breaks every mod built against
//! it, so it is a new version, never an edit here.

use std::collections::BTreeMap;

use patina_wire::{Error, Reader, Spell, Wire, Writer, from_bytes, to_bytes};
// The derives, as `patina_wire::{Wire, Spell}` are with the `derive` feature.
use patina_wire_derive::{Spell, Wire};

/// `value` writes `bytes`, and `bytes` read back as `value`.
fn row<T: Wire + PartialEq + std::fmt::Debug>(value: T, bytes: &[u8]) {
    assert_eq!(to_bytes(&value), bytes, "{value:?} writes");
    assert_eq!(from_bytes::<T>(bytes), Ok(value), "{bytes:02x?} reads");
}

#[derive(Wire, Spell, Debug, PartialEq)]
struct Order {
    item: String,
    count: i64,
}

#[derive(Wire, Spell, Debug, PartialEq, Clone, Copy)]
enum Weather {
    Sun,
    Rain,
}

#[derive(Wire, Spell, Debug, PartialEq)]
enum BuyError {
    SoldOut,
    TooPoor { need: i64 },
}

#[test]
fn varint() {
    let rows: &[(u64, &[u8])] = &[
        (0, &[0x00]),
        (1, &[0x01]),
        (127, &[0x7f]),
        (128, &[0x80, 0x01]),
        (300, &[0xac, 0x02]),
        (
            u64::MAX,
            &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
        ),
    ];
    for (v, bytes) in rows {
        let mut w = Writer::new();
        w.varint(*v);
        assert_eq!(w.as_bytes(), *bytes, "{v}");
        let mut r = Reader::new(bytes);
        assert_eq!(r.varint(), Ok(*v));
        assert_eq!(r.finish(), Ok(()));
    }
}

#[test]
fn int() {
    row(0i64, &[0x00]);
    row(-1i64, &[0x01]);
    row(1i64, &[0x02]);
    row(-2i64, &[0x03]);
    row(2i64, &[0x04]);
    row(63i64, &[0x7e]);
    row(-64i64, &[0x7f]);
    row(64i64, &[0x80, 0x01]);
    row(
        i64::MAX,
        &[0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
    );
    row(
        i64::MIN,
        &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
    );
    // A narrower Rust integer is the same `int`, unsigned ones zigzagged too.
    row(5u32, &[0x0a]);
    row(-3i8, &[0x05]);
}

#[test]
fn float() {
    row(1.5f64, &[0, 0, 0, 0, 0, 0, 0xf8, 0x3f]);
    row(-2.0f64, &[0, 0, 0, 0, 0, 0, 0x00, 0xc0]);
    // A quantity is a float in its unit: `2.5s` as a `time`.
    row(2.5f64, &[0, 0, 0, 0, 0, 0, 0x04, 0x40]);
}

#[test]
fn bool() {
    row(true, &[0x01]);
    row(false, &[0x00]);
    // Patina reads any byte but 0 as true.
    assert_eq!(from_bytes::<bool>(&[0x02]), Ok(true));
}

#[test]
fn text() {
    row(String::from("ada"), &[0x03, b'a', b'd', b'a']);
    row(String::new(), &[0x00]);
    row(String::from("é"), &[0x02, 0xc3, 0xa9]);
    assert_eq!(from_bytes::<String>(&[0x01, 0xff]), Err(Error::Utf8));
}

#[test]
fn nothing() {
    row((), &[]);
}

#[test]
fn structure() {
    let order = Order {
        item: "rope".into(),
        count: 2,
    };
    row(order, &[0x04, b'r', b'o', b'p', b'e', 0x04]);
}

#[test]
fn enums() {
    row(Weather::Sun, &[0x00]);
    row(Weather::Rain, &[0x01]);
    row(BuyError::SoldOut, &[0x00]);
    row(BuyError::TooPoor { need: 5 }, &[0x01, 0x0a]);
    assert_eq!(from_bytes::<Weather>(&[0x02]), Err(Error::UnknownCase(2)));
}

#[test]
fn list() {
    row(vec![1i64, 2, 3], &[0x03, 0x02, 0x04, 0x06]);
    row(Vec::<i64>::new(), &[0x00]);
}

#[test]
fn map() {
    row(
        BTreeMap::from([(String::from("a"), 1i64)]),
        &[0x01, 0x01, b'a', 0x02],
    );
    assert_eq!(
        from_bytes::<BTreeMap<i64, bool>>(&[0x02, 0x02, 0x01, 0x02, 0x00]),
        Err(Error::DuplicateKey)
    );
}

#[test]
fn optional_tagged() {
    row(Some(5i64), &[0x01, 0x0a]);
    row(None::<i64>, &[0x00]);
    row(Some(BuyError::SoldOut), &[0x01, 0x00]);
    row(vec![Some(1i64), None], &[0x02, 0x01, 0x02, 0x00]);
}

#[test]
fn optional_niche() {
    row(Some(Weather::Rain), &[0x01]);
    row(None::<Weather>, &[0xff, 0xff, 0xff, 0xff, 0x0f]);
}

/// A call's arguments are its parameters' values one after another, as a tuple
/// writes them: `add(2, -3)`.
#[test]
fn arguments() {
    row((2i64, -3i64), &[0x04, 0x05]);
    row((String::from("ada"), true), &[0x03, b'a', b'd', b'a', 0x01]);
}

/// A function that can fail answers its error's bytes, flagged as a failure beside
/// them by the call: the bytes alone are the error's value.
#[test]
fn fails() {
    let ok: Result<i64, BuyError> = Ok(7);
    let failed: Result<i64, BuyError> = Err(BuyError::TooPoor { need: 5 });
    let answer = |r: &Result<i64, BuyError>| match r {
        Ok(v) => (false, to_bytes(v)),
        Err(e) => (true, to_bytes(e)),
    };
    assert_eq!(answer(&ok), (false, vec![0x0e]));
    assert_eq!(answer(&failed), (true, vec![0x01, 0x0a]));
}

/// A host's value types, as Manifold's profile declares them (the page's "Host
/// value types"), and a host-run handle.
#[test]
fn host_values() {
    use patina_wire::host::Part;
    assert_eq!(
        ["int", "float", "bool", "varint", "handle", "text"].map(|w| Part::from_word(w)),
        Part::ALL.map(Some)
    );
    // A point `(1.5, 0, -2)`: `["float", "float", "float"]`.
    assert_eq!(
        to_bytes(&(1.5f64, 0.0f64, -2.0f64)),
        [
            0, 0, 0, 0, 0, 0, 0xf8, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xc0
        ]
    );
    // A block position `(1, -1, 64)`: `["int", "int", "int"]`.
    assert_eq!(to_bytes(&(1i64, -1i64, 64i64)), [0x02, 0x01, 0x80, 0x01]);
    // An item stack held by handle 3, of kind "cash:gold", 5 of it:
    // `["handle", "text", "int"]`.
    let mut w = Writer::new();
    w.varint(3);
    w.text("cash:gold");
    w.int(5);
    assert_eq!(
        w.into_bytes(),
        [
            0x03, 0x09, b'c', b'a', b's', b'h', b':', b'g', b'o', b'l', b'd', 0x0a
        ]
    );
}

#[test]
fn malformed() {
    assert_eq!(from_bytes::<i64>(&[0x80]), Err(Error::End));
    assert_eq!(from_bytes::<i64>(&[0xff; 11]), Err(Error::Varint));
    assert_eq!(
        from_bytes::<i64>(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02]),
        Err(Error::Varint)
    );
    assert_eq!(from_bytes::<i64>(&[0x02, 0x00]), Err(Error::Trailing(1)));
    assert_eq!(
        from_bytes::<i32>(&[0x80, 0x80, 0x80, 0x80, 0x10]),
        Err(Error::OutOfRange)
    );
    assert_eq!(from_bytes::<String>(&[0x05, b'a']), Err(Error::End));
}

#[test]
fn spellings() {
    assert_eq!(Order::spelling(), "struct Order{item:string,count:int}");
    assert_eq!(Weather::spelling(), "enum Weather{sun,rain}");
    assert_eq!(
        BuyError::spelling(),
        "enum BuyError{sold_out(),too_poor(need:int)}"
    );
    assert_eq!(<Option<Weather>>::spelling(), "enum Weather{sun,rain}?");
    assert_eq!(<BTreeMap<String, Vec<f64>>>::spelling(), "[string:[float]]");
    assert_eq!(<()>::spelling(), "nothing");
}
