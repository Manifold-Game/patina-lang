//! Rung 13: text a run makes, run by the IR interpreter. `player.id` is a player's
//! lasting id as the text of a UUID, worked out from the two halves the engine's
//! `player-id` gives (`high` its first eight bytes, big-endian); a record's id in a
//! run is full, its entry's key before it.

use patina_interp::{Machine, NoHost, Val};
use patina_ir::Module;

fn text(high: u64, low: u64) -> String {
    let module = Module {
        functions: patina_ir::runtime::functions()
            .into_iter()
            .chain([patina_manifold::world::player_id_fn()])
            .collect(),
        // The heap pointer and the heap's base, set when the module is laid out.
        globals: vec![0, 0],
        ..Module::default()
    };
    let mut m = Machine::new(&module, NoHost);
    let out = m
        .call(
            patina_manifold::world::PLAYER_ID,
            &[Val::I64(high as i64), Val::I64(low as i64)],
        )
        .unwrap();
    let (ptr, len) = (out[0].i32() as u32, out[1].i32() as u32);
    String::from_utf8(m.mem.read(ptr, len).unwrap().to_vec()).unwrap()
}

#[test]
fn a_players_id_is_written_as_a_uuid_is() {
    let bytes: [u8; 16] = [
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32,
        0x10,
    ];
    let high = u64::from_be_bytes(bytes[..8].try_into().unwrap());
    let low = u64::from_be_bytes(bytes[8..].try_into().unwrap());
    assert_eq!(text(high, low), "01234567-89ab-cdef-fedc-ba9876543210");
    assert_eq!(text(0, 0), "00000000-0000-0000-0000-000000000000");
    assert_eq!(
        text(u64::MAX, u64::MAX),
        "ffffffff-ffff-ffff-ffff-ffffffffffff"
    );
}

/// Rung 13: a run's ids are full. A record directly in an entry has its entry's
/// key and `/` before its id; a `ref` written in full is as it was.
fn full(key: &str, id: &str) -> String {
    let module = Module {
        functions: patina_ir::runtime::functions()
            .into_iter()
            .chain([patina_manifold::world::full_id_fn()])
            .collect(),
        globals: vec![0, 0],
        ..Module::default()
    };
    let mut m = Machine::new(&module, NoHost);
    let (k, i) = (4096u32, 8192u32);
    m.mem.ensure(16384);
    m.mem.write(k, key.as_bytes()).unwrap();
    m.mem.write(i, id.as_bytes()).unwrap();
    let out = m
        .call(
            patina_manifold::world::FULL_ID,
            &[
                Val::I32(k as i32),
                Val::I32(key.len() as i32),
                Val::I32(i as i32),
                Val::I32(id.len() as i32),
            ],
        )
        .unwrap();
    let (ptr, len) = (out[0].i32() as u32, out[1].i32() as u32);
    String::from_utf8(m.mem.read(ptr, len).unwrap().to_vec()).unwrap()
}

#[test]
fn a_records_id_in_a_run_has_its_entrys_key() {
    assert_eq!(
        full("game:harvest", "first_seeds"),
        "game:harvest/first_seeds"
    );
    assert_eq!(full("game:harvest", "game:winter/thaw"), "game:winter/thaw");
}
