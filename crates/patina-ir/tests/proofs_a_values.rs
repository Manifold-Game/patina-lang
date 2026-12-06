//! Decided rules of "Types and values" (docs/decisions.md) run on the interpreter:
//! `floor` and `ceil` at run time, a float past the largest int saturating, and assets
//! compared by their key.

mod support;

use crate::support::{check_with, compile};
use patina_interp::Val;
use patina_interp::world::World;
use patina_sema::Assets;

/// `floor(x)` and `ceil(x)` make a plain float a whole number at run time, and a
/// value past the largest (or smallest) int saturates, as `round`'s does
/// [decided under the owner's delegation, 2026-11-11].
#[test]
fn floor_and_ceil_run_and_a_float_past_an_int_saturates() {
    let c = compile(
        "component Counter {
    fn down(x: float) -> int {
        return floor(x)
    }
    fn up(x: float) -> int {
        return ceil(x)
    }
    fn nearest(x: float) -> int {
        return round(x)
    }
}
",
    );
    let mut w = World::new(&c);
    let mut call = |f: &str, x: f64| w.call(f, &[Val::F64(x)]).unwrap()[0].i64();
    for (x, down, up) in [
        (2.5, 2, 3),
        (-2.5, -3, -2),
        (2.0, 2, 2),
        (-0.25, -1, 0),
        (0.75, 0, 1),
        (1e15 + 0.5, 1_000_000_000_000_000, 1_000_000_000_000_001),
    ] {
        assert_eq!(call("Counter.down", x), down, "floor({x})");
        assert_eq!(call("Counter.up", x), up, "ceil({x})");
    }
    // Past the largest int: the largest, and past the smallest: the smallest.
    for f in ["Counter.down", "Counter.up", "Counter.nearest"] {
        assert_eq!(call(f, 1e300), i64::MAX, "{f}(1e300)");
        assert_eq!(call(f, f64::INFINITY), i64::MAX, "{f}(inf)");
        assert_eq!(call(f, -1e300), i64::MIN, "{f}(-1e300)");
        assert_eq!(call(f, f64::NEG_INFINITY), i64::MIN, "{f}(-inf)");
        assert_eq!(call(f, 9.3e18), i64::MAX, "{f}(9.3e18)");
    }
}

/// `==` compares assets by their key at run time: the same key is equal wherever the
/// value came from, two keys differ [decided under the owner's delegation, 2026-11-16].
#[test]
fn assets_compare_by_their_key_at_run_time() {
    let assets = Assets::parse("sound test:creak\nsound test:thud\n");
    let checked = check_with(
        "component Door {
    fn pick(n: int) -> Sound {
        if n > 0 {
            return @test:thud
        }
        return @test:creak
    }

    fn same(a: int, b: int) -> bool {
        return pick(a) == pick(b)
    }

    fn differs(a: int, b: int) -> bool {
        return pick(a) != pick(b)
    }

    fn is_last(n: int) -> bool {
        let last: Sound = @test:creak
        return pick(n) == last
    }
}
",
        &assets,
    );
    let c = checked.compiled.unwrap_or_else(|| {
        panic!("it checks: {:#?}", checked.diagnostics);
    });
    let mut w = World::new(&c);
    let mut ask = |f: &str, args: &[i64]| {
        let args: Vec<Val> = args.iter().map(|n| Val::I64(*n)).collect();
        w.call(f, &args).unwrap()[0].i32() != 0
    };
    assert!(ask("Door.same", &[1, 2]), "thud == thud");
    assert!(ask("Door.same", &[0, -1]), "creak == creak");
    assert!(!ask("Door.same", &[1, 0]), "thud != creak");
    assert!(ask("Door.differs", &[1, 0]));
    assert!(!ask("Door.differs", &[0, 0]));
    // An asset written in place against one a function gave: the key decides.
    assert!(ask("Door.is_last", &[0]));
    assert!(!ask("Door.is_last", &[1]));
}
