//! Rung 13: `player.id` is a player's lasting id as the text of a UUID, worked out
//! in the run from the two halves the engine's `player-id` gives (`high` its first
//! eight bytes, big-endian). Run by the IR interpreter.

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
    assert_eq!(text(u64::MAX, u64::MAX), "ffffffff-ffff-ffff-ffff-ffffffffffff");
}
