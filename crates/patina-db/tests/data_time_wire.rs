//! R9-3 (the owner's decision, 2026-12-05, accepting r9/quests' calls): a time a data
//! file holds, as the guest reads and writes it (`patina_link::codec::data_time`). Handed
//! to another mod inside a struct's canonical bytes, a time keeps whole milliseconds,
//! the nearest; read back, it is that many. Text that is no time, which only a data
//! pack no build checked can hold, fails the read. Run by the IR interpreter.

use patina_interp::{Machine, NoHost, Trap, Val};
use patina_ir::build::FnBuilder;
use patina_ir::{Inst, Module, ValTy};
use patina_link::codec::data_time::{READ, WRITE, read_fn, write_fn};

/// A module of the two functions, and the runtime they call. A failed read's host
/// call traps.
fn module() -> Module {
    let mut m = Module {
        functions: patina_ir::runtime::functions()
            .into_iter()
            .chain(patina_ir::strings::functions())
            .collect(),
        globals: vec![0, 0],
        ..Module::default()
    };
    let read = read_fn(&mut m);
    m.functions.push(read);
    m.functions.push(write_fn());
    let mut fail = FnBuilder::new(
        patina_manifold::glue_ext::FAIL_HERE,
        vec![ValTy::I32, ValTy::I32],
        vec![],
    );
    fail.emit(Inst::Trap);
    m.functions.push(fail.finish());
    m
}

/// The text a time of `secs` seconds is handed on as.
fn written(secs: f64) -> String {
    let module = module();
    let mut m = Machine::new(&module, NoHost);
    let r = m.call(WRITE, &[Val::F64(secs)]).unwrap();
    let (at, n) = (r[0].i32() as u32, r[1].i32() as u32);
    String::from_utf8(m.mem.read(at, n).unwrap().to_vec()).unwrap()
}

/// The seconds `text` reads as.
fn read(text: &str) -> Result<f64, Trap> {
    let module = module();
    let mut m = Machine::new(&module, NoHost);
    let at = 1 << 16;
    m.mem.ensure(at + 64);
    m.mem.write(at, text.as_bytes()).unwrap();
    let r = m.call(READ, &[Val::I32(at as i32), Val::I32(text.len() as i32)])?;
    Ok(r[0].f64())
}

/// A time handed on is its whole milliseconds, the nearest, and reads back as that
/// many: a day, an hour and a half, a second and a quarter of a millisecond, and a
/// time of no length.
#[test]
fn a_time_handed_to_another_mod_keeps_whole_milliseconds() {
    for (secs, text) in [
        (86_400.0, "86400000ms"),
        (5_400.0, "5400000ms"),
        (1.000_25, "1000ms"),
        (1.234_6, "1235ms"),
        (0.0, "0ms"),
    ] {
        assert_eq!(written(secs), text, "{secs}");
        let back = read(text).unwrap();
        assert!(
            (back - (secs * 1000.0).round() / 1000.0).abs() < 1e-9,
            "{text}: {back}"
        );
    }
}

/// Text that is no time fails the read, every read of it: a data pack no build
/// checked is the only place it comes from.
#[test]
fn text_that_is_no_time_fails_each_read() {
    for bad in ["1dd", "1x", "", "d"] {
        for _ in 0..2 {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
    assert_eq!(read("1.5s").unwrap(), 1.5);
}
