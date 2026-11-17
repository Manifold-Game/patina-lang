//! Rung 13: what a request may carry beyond plain values, decoded by the mod's
//! `patina.request.values`, run by the IR interpreter. A record is sent as its full
//! id (a string); an optional as a tag byte and its value when there is one; a
//! value with a default may be left out, with every one after it. A mod whose
//! requests carry none of these has the decoder it had before.

use patina_interp::{Machine, NoHost, Val};
use patina_ir::Module;
use patina_manifold::requests::{
    BOOL, DEFAULTED, GIVEN, INT, OPTIONAL, SOME, STR, VALUES, values_fn,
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
    let module = Module {
        functions: patina_ir::runtime::functions()
            .into_iter()
            .chain([values_fn(true), patina_manifold::codec::varint_read()])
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
    (r[0].i32() != 0, vals)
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
