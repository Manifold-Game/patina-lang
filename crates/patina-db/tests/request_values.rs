//! Rung 13: what a request may carry beyond plain values, decoded by the mod's
//! `patina.request.values`, run by the IR interpreter. A record is sent as its full
//! id (a string); an optional as a tag byte and its value when there is one; a
//! value with a default may be left out, with every one after it. A mod whose
//! requests carry none of these has the decoder it had before.

use patina_interp::{Machine, NoHost, Val};
use patina_ir::Module;
use patina_manifold::requests::{
    BOOL, DEFAULTED, GIVEN, INT, NOT_UTF8, OPTIONAL, SOME, STR, VALUES, values_fn,
};

/// Client code's zigzag varint.
fn zigzag(v: i64, out: &mut Vec<u8>) {
    let mut u = ((v << 1) ^ (v >> 63)) as u64;
    loop {
        let byte = (u & 0x7f) as u8;
        u >>= 7;
        if u == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

/// `values` over `bytes` for a handler whose values are `kinds`: ok, and each
/// value's first eight bytes and its flags.
fn decode(kinds: &[u32], bytes: &[u8], screen: bool) -> (bool, Vec<(i64, u32)>) {
    let (answer, vals) = answer(kinds, bytes, screen, false);
    (answer != 0, vals)
}

/// [`decode`] in a mod whose requests carry a `string` or not (`text`), with the
/// decoder's whole answer: 1 ok, 0 not, [`NOT_UTF8`].
fn answer(kinds: &[u32], bytes: &[u8], screen: bool, text: bool) -> (i32, Vec<(i64, u32)>) {
    let module = Module {
        functions: patina_ir::runtime::functions()
            .into_iter()
            .chain(patina_ir::strings::functions())
            .chain([values_fn(true, text), patina_manifold::codec::varint_read()])
            .collect(),
        globals: vec![0, 0],
        ..Module::default()
    };
    let mut m = Machine::new(&module, NoHost);
    let (at, table, out) = (4096u32, 8192u32, 12288u32);
    m.mem.ensure(16384);
    m.mem.write(at, bytes).unwrap();
    let words: Vec<u8> = kinds.iter().flat_map(|k| k.to_le_bytes()).collect();
    m.mem.write(table, &words).unwrap();
    let r = m
        .call(
            VALUES,
            &[
                Val::I32(at as i32),
                Val::I32(bytes.len() as i32),
                Val::I32(screen as i32),
                Val::I32(table as i32),
                Val::I32(kinds.len() as i32),
                Val::I32(out as i32),
            ],
        )
        .unwrap();
    let mut vals = Vec::new();
    for k in 0..kinds.len() as u32 {
        let v = m.mem.read(out + 16 * k, 8).unwrap();
        let f = m.mem.read(out + 16 * k + 12, 4).unwrap();
        vals.push((
            i64::from_le_bytes(v.try_into().unwrap()),
            u32::from_le_bytes(f.try_into().unwrap()),
        ));
    }
    (r[0].i32(), vals)
}

/// `claim(player, quest: Quest, choice: int? = none)`: the quest's id, then the
/// choice.
const CLAIM: [u32; 2] = [STR, INT | OPTIONAL | DEFAULTED];

fn quest(id: &str) -> Vec<u8> {
    let mut b = vec![id.len() as u8];
    b.extend_from_slice(id.as_bytes());
    b
}

#[test]
fn an_optional_is_a_tag_and_its_value() {
    let mut bytes = quest("game:harvest/first_seeds");
    bytes.push(1);
    zigzag(2, &mut bytes);
    let (ok, vals) = decode(&CLAIM, &bytes, false);
    assert!(ok);
    assert_eq!(vals[1], (2, GIVEN | SOME));
    let mut bytes = quest("game:harvest/first_seeds");
    bytes.push(0);
    let (ok, vals) = decode(&CLAIM, &bytes, false);
    assert!(ok);
    assert_eq!(vals[1].1, GIVEN);
}

#[test]
fn a_value_with_a_default_may_be_left_out() {
    let (ok, vals) = decode(&CLAIM, &quest("game:harvest/first_seeds"), false);
    assert!(ok);
    assert_eq!(vals[0].1, GIVEN);
    assert_eq!(vals[1].1, 0);
}

#[test]
fn a_value_without_one_may_not() {
    let (ok, _) = decode(&CLAIM, &[], false);
    assert!(!ok);
    // An optional's tag that is neither 0 nor 1.
    let mut bytes = quest("q");
    bytes.push(2);
    let (ok, _) = decode(&CLAIM, &bytes, false);
    assert!(!ok);
    // Bytes left over.
    let mut bytes = quest("q");
    bytes.extend([0, 7]);
    let (ok, _) = decode(&CLAIM, &bytes, false);
    assert!(!ok);
}

#[test]
fn a_screen_sends_the_values_there_are() {
    // A screen's list: its count, then each value with its kind (`Str` is 4).
    let mut bytes = vec![1, 4];
    bytes.extend(quest("q"));
    let (ok, vals) = decode(&CLAIM, &bytes, true);
    assert!(ok);
    assert_eq!(vals[0].1, GIVEN);
    assert_eq!(vals[1].1, 0);
    // A list longer than the handler's values.
    let (ok, _) = decode(&[BOOL], &[2, 3, 1, 3, 0], true);
    assert!(!ok);
}

/// A client's string: its length, then its bytes, as postcard writes one.
fn string(bytes: &[u8]) -> Vec<u8> {
    let mut b = vec![bytes.len() as u8];
    b.extend_from_slice(bytes);
    b
}

/// N08: in a mod whose requests carry a `string`, each string's bytes are checked
/// before a handler sees them. UTF-8 is ok; the handler's values exactly, but a
/// string (an optional's too, in either form) that isn't UTF-8 is [`NOT_UTF8`]; a
/// string that doesn't fit is not ok, unread. In a mod without one the decoder is
/// as it was: nothing is checked.
#[test]
fn a_string_that_is_not_utf8_is_refused() {
    // `rename(player, to: string, times: int)`.
    let rename = [STR, INT];
    let with = |s: &[u8]| {
        let mut b = string(s);
        zigzag(3, &mut b);
        b
    };
    assert_eq!(answer(&rename, &with("Zoë".as_bytes()), false, true).0, 1);
    assert_eq!(answer(&rename, &with(b""), false, true).0, 1);
    // A byte no character starts with, a lone continuation byte, an overlong `/`, a
    // surrogate, past U+10FFFF, a character cut off at the string's end (its last
    // byte is the next value's).
    for bad in [
        &b"Z\xffe"[..],
        b"\x80",
        b"\xc0\xaf",
        b"\xed\xa0\x80",
        b"\xf4\x90\x80\x80",
        b"Zo\xc3",
    ] {
        assert_eq!(
            answer(&rename, &with(bad), false, true).0,
            NOT_UTF8,
            "{bad:02x?}"
        );
        // A mod whose requests carry no string checks none (as before N08).
        assert_eq!(answer(&rename, &with(bad), false, false).0, 1, "{bad:02x?}");
    }
    // Not the values (a byte left over): not ok, whatever the string.
    let mut over = with(b"Z\xffe");
    over.push(0);
    assert_eq!(answer(&rename, &over, false, true).0, 0);
    // A string longer than the bytes left: never read.
    assert_eq!(answer(&rename, &[40, b'Z'], false, true).0, 0);
    // A screen's: a list of two, a `Str` (4) and a `U32` (1).
    let mut screen = vec![2, 4];
    screen.extend(string(b"\xed\xa0\x80"));
    screen.extend([1, 3]);
    assert_eq!(answer(&rename, &screen, true, true).0, NOT_UTF8);
    let mut screen = vec![2, 4];
    screen.extend(string("中".as_bytes()));
    screen.extend([1, 3]);
    assert_eq!(answer(&rename, &screen, true, true).0, 1);
    // An optional string: its tag, then the string.
    let note = [STR | OPTIONAL | DEFAULTED];
    let mut some = vec![1];
    some.extend(string(b"\xc3\x28"));
    assert_eq!(answer(&note, &some, false, true).0, NOT_UTF8);
    assert_eq!(answer(&note, &[0], false, true).0, 1);
    assert_eq!(answer(&note, &[], false, true).0, 1);
}

/// A screen's value: its kind, then its bytes. `F32` (2) is four bytes, little end.
fn screen_f32(x: f32) -> Vec<u8> {
    let mut b = vec![2];
    b.extend(x.to_bits().to_le_bytes());
    b
}

/// A screen sends a number written in its document (`Literal(3)`) and a script's
/// number it shows as an `F32`: an `int` takes one that is whole, as the number it
/// is [A2: rung 10]. A fraction, an infinity or NaN is no `int`, and the request is
/// dropped.
#[test]
fn a_screen_sends_an_int_as_a_whole_f32() {
    for (x, n) in [
        (3.0f32, 3i64),
        (0.0, 0),
        (-0.0, 0),
        (-25.0, -25),
        (16_777_216.0, 16_777_216),
        (-9_223_372_036_854_775_808.0, i64::MIN),
    ] {
        let mut bytes = vec![1];
        bytes.extend(screen_f32(x));
        let (ok, vals) = decode(&[INT], &bytes, true);
        assert!(ok, "{x}");
        assert_eq!(vals[0], (n, GIVEN), "{x}");
    }
    for x in [
        2.5f32,
        -0.5,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        1e30,
        9_223_372_036_854_775_808.0,
    ] {
        let mut bytes = vec![1];
        bytes.extend(screen_f32(x));
        assert!(!decode(&[INT], &bytes, true).0, "{x}");
    }
    // An optional `int` too: `claim`'s choice.
    let mut bytes = vec![2, 4];
    bytes.extend(quest("q"));
    bytes.extend(screen_f32(2.0));
    let (ok, vals) = decode(&CLAIM, &bytes, true);
    assert!(ok);
    assert_eq!(vals[1], (2, GIVEN | SOME));
    // Client code still sends its zigzag varint, never a float.
    let mut bytes = Vec::new();
    zigzag(-7, &mut bytes);
    assert_eq!(decode(&[INT], &bytes, false), (true, vec![(-7, GIVEN)]));
}
