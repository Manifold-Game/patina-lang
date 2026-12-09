//! `patina-wire`'s decoders never panic or hang on any bytes, and what they read
//! writes back to bytes they read the same (`docs/fuzzing.md`). Values written read
//! back as they were. The types are Rust's own rows of the encoding and the
//! `#[derive(Wire)]` shapes the crate's own tests define (`patina-wire/tests/derive.rs`):
//! generics, renames, tuple, unit and empty forms, enums with and without values.

use std::collections::BTreeMap;
use std::time::Duration;

use patina_fuzz::campaign::programs;
use patina_fuzz::rng::Rng;
use patina_wire::{Reader, Wire, Writer, from_bytes, to_bytes};
use patina_wire_derive::{Spell, Wire};

// The shapes `patina-wire/tests/derive.rs` derives, declared alike.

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

#[derive(Wire, Spell, Debug, PartialEq, Clone, Copy)]
enum Level {
    HTTPError = 7,
    Low2High = 3,
}

#[derive(Wire, Debug, PartialEq)]
enum Never {}

/// The law for one type on `bytes`: reading never panics, and what reads writes
/// bytes that read back to the same bytes.
fn law<T: Wire>(bytes: &[u8]) -> Result<(), String> {
    let Ok(v) = from_bytes::<T>(bytes) else {
        return Ok(());
    };
    let again = to_bytes(&v);
    let back: T = from_bytes(&again)
        .map_err(|e| format!("rewrite: {bytes:?} read, written {again:?}, which reads as {e}"))?;
    let third = to_bytes(&back);
    if third != again {
        return Err(format!(
            "rewrite: {bytes:?} read and written {again:?}, read and written again {third:?}"
        ));
    }
    Ok(())
}

/// Each type the bytes are read as, by its name.
type Law = fn(&[u8]) -> Result<(), String>;

const LAWS: &[(&str, Law)] = &[
    ("i64", law::<i64>),
    ("i8", law::<i8>),
    ("u16", law::<u16>),
    ("u32", law::<u32>),
    ("i32", law::<i32>),
    ("f64", law::<f64>),
    ("bool", law::<bool>),
    ("String", law::<String>),
    ("()", law::<()>),
    ("Option<i64>", law::<Option<i64>>),
    ("Option<Level>", law::<Option<Level>>),
    ("Option<Option<Level>>", law::<Option<Option<Level>>>),
    ("Option<Shape>", law::<Option<Shape>>),
    ("Vec<i64>", law::<Vec<i64>>),
    ("Vec<String>", law::<Vec<String>>),
    ("Vec<Vec<bool>>", law::<Vec<Vec<bool>>>),
    ("Vec<Shape>", law::<Vec<Shape>>),
    ("BTreeMap<i64, String>", law::<BTreeMap<i64, String>>),
    (
        "BTreeMap<String, Vec<f64>>",
        law::<BTreeMap<String, Vec<f64>>>,
    ),
    ("(i64, String, bool)", law::<(i64, String, bool)>),
    ("Box<Unnamed>", law::<Box<Unnamed>>),
    ("Both<i64>", law::<Both<i64>>),
    ("Both<Level>", law::<Both<Level>>),
    ("Tuple", law::<Tuple>),
    ("Empty", law::<Empty>),
    ("Shape", law::<Shape>),
    ("Unnamed", law::<Unnamed>),
    ("Level", law::<Level>),
    ("Never", law::<Never>),
    // Lists of items that take no bytes, which no list may hold: a length past the
    // bytes left doesn't read, so these read at most what the bytes hold
    // (`a_list_of_nothing_reads_no_further_than_its_bytes`).
    ("Vec<()>", law::<Vec<()>>),
    ("Vec<Empty>", law::<Vec<Empty>>),
];

/// The reader's primitives in any order on any bytes: none panics, and the reader
/// never stands past the bytes' end.
fn primitives(bytes: &[u8], order: &[u8]) -> Result<(), String> {
    let mut r = Reader::new(bytes);
    for o in order {
        let _ = match o % 9 {
            0 => r.varint().map(|_| ()),
            1 => r.int().map(|_| ()),
            2 => r.float().map(|_| ()),
            3 => r.bool().map(|_| ()),
            4 => r.case().map(|_| ()),
            5 => r.length().map(|_| ()),
            6 => r.tag().map(|_| ()),
            7 => r.text().map(|_| ()),
            _ => r.raw(usize::from(*o)).map(|_| ()),
        };
        if r.position() > bytes.len() || r.position() + r.remaining() != bytes.len() {
            return Err(format!(
                "reader: at {} with {} left of {} bytes",
                r.position(),
                r.remaining(),
                bytes.len()
            ));
        }
    }
    let _ = r.finish();
    Ok(())
}

/// Bytes to read: random, a varint run, or a value's bytes changed.
fn bytes(r: &mut Rng) -> Vec<u8> {
    let n = r.below(24) as usize;
    match r.below(4) {
        0 => (0..n).map(|_| r.next_u64() as u8).collect(),
        1 => (0..n)
            .map(|_| *r.pick(&[0u8, 1, 2, 0x7f, 0x80, 0xff, 0x0f]))
            .collect(),
        _ => {
            let mut b = some_value(r);
            for _ in 0..1 + r.below(3) {
                if b.is_empty() {
                    break;
                }
                let i = r.index(b.len());
                match r.below(4) {
                    0 => b[i] ^= 1 << r.below(8),
                    1 => {
                        b.remove(i);
                    }
                    2 => b.insert(i, r.next_u64() as u8),
                    _ => b.truncate(i),
                }
            }
            b
        }
    }
}

fn text(r: &mut Rng) -> String {
    (0..r.below(6))
        .map(|_| *r.pick(&['a', 'é', '€', '\u{10348}', '\0', ' ']))
        .collect()
}

fn float(r: &mut Rng) -> f64 {
    match r.below(4) {
        0 => f64::from_bits(r.next_u64()),
        1 => *r.pick(&[0.0, -0.0, f64::INFINITY, f64::NAN, f64::MIN_POSITIVE, 1.5]),
        _ => r.range(-1000, 1000) as f64 / 8.0,
    }
}

fn int(r: &mut Rng) -> i64 {
    match r.below(3) {
        0 => r.next_u64() as i64,
        1 => *r.pick(&[0, -1, 1, i64::MIN, i64::MAX, 63, 64, -64, -65]),
        _ => r.range(-300, 300),
    }
}

fn shape(r: &mut Rng) -> Shape {
    match r.below(3) {
        0 => Shape::Dot,
        1 => Shape::Circle { radius: float(r) },
        _ => Shape::Rect {
            w: float(r),
            h: float(r),
        },
    }
}

/// The bytes of a random value of a random one of the types.
fn some_value(r: &mut Rng) -> Vec<u8> {
    match r.below(10) {
        0 => to_bytes(&int(r)),
        1 => to_bytes(&float(r)),
        2 => to_bytes(&text(r)),
        3 => to_bytes(&(0..r.below(4)).map(|_| int(r)).collect::<Vec<_>>()),
        4 => to_bytes(
            &(0..r.below(3))
                .map(|_| (int(r), text(r)))
                .collect::<BTreeMap<_, _>>(),
        ),
        5 => to_bytes(&(0..r.below(3)).map(|_| shape(r)).collect::<Vec<_>>()),
        6 => to_bytes(&Both {
            first: int(r),
            r#type: r.chance(1, 2).then(|| int(r)),
        }),
        7 => to_bytes(&Unnamed::Two(int(r), text(r))),
        8 => {
            let v: Option<Option<Level>> = match r.below(4) {
                0 => None,
                1 => Some(None),
                2 => Some(Some(Level::HTTPError)),
                _ => Some(Some(Level::Low2High)),
            };
            to_bytes(&v)
        }
        _ => to_bytes(&(int(r), text(r), r.chance(1, 2))),
    }
}

/// A case: the bytes, the types they are read as (an index into [`LAWS`]), and an
/// order of primitives.
#[derive(Clone, Debug)]
struct Case {
    bytes: Vec<u8>,
    laws: Vec<usize>,
    order: Vec<u8>,
}

fn make(r: &mut Rng) -> Case {
    let bytes = bytes(r);
    let laws = (0..4).map(|_| r.index(LAWS.len())).collect();
    let order = (0..r.below(8)).map(|_| r.next_u64() as u8).collect();
    Case { bytes, laws, order }
}

fn check(c: &Case) -> Result<(), String> {
    for &i in &c.laws {
        let (name, law) = LAWS[i];
        law(&c.bytes).map_err(|e| format!("{e} (as {name})"))?;
    }
    primitives(&c.bytes, &c.order)
}

fn smaller(c: &Case) -> Vec<Case> {
    let mut out = Vec::new();
    for i in 0..c.bytes.len() {
        let mut d = c.clone();
        d.bytes.remove(i);
        out.push(d);
    }
    for i in 0..c.laws.len() {
        let mut d = c.clone();
        d.laws.remove(i);
        out.push(d);
    }
    out
}

fn show(c: &Case) -> String {
    let names: Vec<&str> = c.laws.iter().map(|i| LAWS[*i].0).collect();
    format!("bytes {:?} as {names:?}, primitives {:?}", c.bytes, c.order)
}

#[test]
fn the_wire_readers_never_crash() {
    programs(
        "wire",
        20000,
        Duration::from_secs(10),
        make,
        check,
        smaller,
        show,
    );
}

/// The finding the campaign made (docs/fuzzing.md, "Findings"): a list of items that
/// take no bytes, read from a length of 2^64 − 1 and nothing after, read that many
/// items one by one, which never ended. A length past the bytes left is refused, so
/// the read stops at once; a list of none still reads.
#[test]
fn a_list_of_nothing_reads_no_further_than_its_bytes() {
    let huge = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
    assert_eq!(from_bytes::<Vec<()>>(&huge), Err(patina_wire::Error::End));
    assert_eq!(
        from_bytes::<Vec<Empty>>(&[0x02]),
        Err(patina_wire::Error::End)
    );
    assert_eq!(from_bytes::<Vec<()>>(&[0x00]), Ok(Vec::new()));
    // A length is at most the bytes left, for a list of anything.
    assert_eq!(
        from_bytes::<Vec<bool>>(&[0x03, 1, 0]),
        Err(patina_wire::Error::End)
    );
    assert_eq!(
        from_bytes::<Vec<bool>>(&[0x02, 1, 0]),
        Ok(vec![true, false])
    );
}

/// What is written reads back as it was: every type's values, bit for bit.
#[test]
fn values_read_back_as_written() {
    let seed = patina_fuzz::base_seed() ^ 0x317E;
    for i in 0..patina_fuzz::cases(5000) {
        let r = &mut Rng::case(seed, i);
        let x = int(r);
        assert_eq!(from_bytes::<i64>(&to_bytes(&x)), Ok(x));
        let f = float(r);
        let g: f64 = from_bytes(&to_bytes(&f)).expect("a float");
        assert_eq!(g.to_bits(), f.to_bits());
        let s = text(r);
        assert_eq!(from_bytes::<String>(&to_bytes(&s)), Ok(s.clone()));
        let m: BTreeMap<i64, String> = (0..r.below(4)).map(|_| (int(r), text(r))).collect();
        assert_eq!(from_bytes(&to_bytes(&m)), Ok(m));
        let b = Both {
            first: Level::Low2High,
            r#type: r.chance(1, 2).then_some(Level::HTTPError),
        };
        assert_eq!(from_bytes(&to_bytes(&b)), Ok(b));
        let u = Unnamed::Two(x, s);
        assert_eq!(from_bytes(&to_bytes(&u)), Ok(u));
        let sh = shape(r);
        let bytes = to_bytes(&sh);
        let back: Shape = from_bytes(&bytes).expect("a shape");
        assert_eq!(to_bytes(&back), bytes, "{sh:?}");
        // A writer's primitives, read back by the reader's.
        let mut w = Writer::new();
        w.int(x);
        w.varint(x as u64);
        w.float(f);
        w.bool(x % 2 == 0);
        let bytes = w.into_bytes();
        let mut rd = Reader::new(&bytes);
        assert_eq!(rd.int(), Ok(x));
        assert_eq!(rd.varint(), Ok(x as u64));
        assert_eq!(rd.float().map(f64::to_bits), Ok(f.to_bits()));
        assert_eq!(rd.bool(), Ok(x % 2 == 0));
        assert_eq!(rd.finish(), Ok(()));
    }
}
