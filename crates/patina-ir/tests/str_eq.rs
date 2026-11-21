//! `runtime::STR_EQ` (criterion 4's C04: eight bytes at a time, then four, then the
//! rest one by one), run by the interpreter: every length up to 40, equal texts and
//! texts that differ in one byte at each place, at every alignment.

use patina_interp::{Host, Machine, Memory, Reply, Trap, Val};
use patina_ir::{Callee, Module, ValTy, runtime};

struct NoHost;

impl Host for NoHost {
    fn call(
        &mut self,
        _: &mut Memory,
        callee: &Callee,
        _: &[Val],
        _: &[ValTy],
    ) -> Result<Reply, Trap> {
        Err(Trap::Host(format!("no host for {callee:?}")))
    }
}

#[test]
fn texts_are_equal_exactly_when_their_bytes_are() {
    let mut module = Module::new();
    module.functions.extend(runtime::functions());
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    let base = m.heap_base() + 64;
    m.mem.ensure(base + 4_096);
    for len in 0u32..=40 {
        for (sa, sb) in [(0u32, 0u32), (1, 0), (3, 5), (7, 2)] {
            let (a, b) = (base + sa, base + 1_024 + sb);
            let text: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            m.mem.write(a, &text).unwrap();
            m.mem.write(b, &text).unwrap();
            let eq = |m: &mut Machine<'_, NoHost>, la: u32, lb: u32| {
                m.call(
                    runtime::STR_EQ,
                    &[
                        Val::I32(a as i32),
                        Val::I32(la as i32),
                        Val::I32(b as i32),
                        Val::I32(lb as i32),
                    ],
                )
                .unwrap()[0]
                    .i32()
            };
            assert_eq!(eq(&mut m, len, len), 1, "len {len}, at {sa}/{sb}");
            if len > 0 {
                assert_eq!(eq(&mut m, len, len - 1), 0, "lengths differ");
            }
            for at in 0..len {
                let mut other = text.clone();
                other[at as usize] ^= 0x40;
                m.mem.write(b, &other).unwrap();
                assert_eq!(
                    eq(&mut m, len, len),
                    0,
                    "len {len}, byte {at}, at {sa}/{sb}"
                );
                m.mem.write(b, &text).unwrap();
            }
        }
    }
}
