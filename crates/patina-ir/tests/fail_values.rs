//! Failing with values [A1, A3] and moments [A8], run by the interpreter: a case's
//! values reach a `match` arm that names them, pass up through `try`, and are
//! dropped by `??`; a moment goes on by a time, and two moments are a time apart.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "enum BuyError { gone, too_poor(need: int, have: int), bag_full }

component Shop {
    var said = 0
    var got = 0
    var seen: Moment
    var later: Moment
    var apart = 0s

    pub fn buy(price: int, coins: int) -> int fails BuyError {
        if price < 0 { fail .gone }
        if coins < price { fail .too_poor(price, have: coins) }
        return price * 10
    }

    pub fn passed(price: int, coins: int) -> int fails BuyError {
        let x = try buy(price, coins: coins)
        return x + 1
    }

    pub fn told(price: int, coins: int) {
        match passed(price, coins: coins) {
            n: int => { got = n }
            .gone => { said = -1 }
            .too_poor(need, have) => { said = need * 100 + have }
            .bag_full => { said = -2 }
        }
    }

    pub fn or_else(price: int, coins: int) {
        got = buy(price, coins: coins) ?? 7
    }

    pub fn timed(at: Moment) {
        seen = at
        later = at + 1.5s
        apart = later - seen
        if later > seen { got = 1 }
    }

    pub fn far(at: Moment) {
        later = at + 100000000000000000s
        seen = at - 100000000000000000s
    }
}
";

fn call(w: &mut World, name: &str, args: &[i64]) {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(&format!("Shop.{name}"), &vals).unwrap();
}

#[test]
fn a_cases_values_reach_the_arm_that_names_them() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "told", &[5, 3]);
    assert_eq!(w.int("Shop", "said"), 503, "need 5, have 3, through `try`");
    let mut w = World::new(&c);
    call(&mut w, "told", &[-1, 3]);
    assert_eq!(w.int("Shop", "said"), -1);
    let mut w = World::new(&c);
    call(&mut w, "told", &[2, 3]);
    assert_eq!(w.int("Shop", "got"), 21, "the success, through `try`");
    assert_eq!(w.int("Shop", "said"), 0);
}

#[test]
fn or_else_drops_what_a_failure_carries() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "or_else", &[5, 3]);
    assert_eq!(w.int("Shop", "got"), 7);
    let mut w = World::new(&c);
    call(&mut w, "or_else", &[2, 3]);
    assert_eq!(w.int("Shop", "got"), 20);
}

#[test]
fn a_moment_goes_on_by_a_time() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "timed", &[1_700_000_000_000]);
    assert_eq!(w.int("Shop", "seen"), 1_700_000_000_000);
    assert_eq!(w.int("Shop", "later"), 1_700_000_001_500);
    assert_eq!(w.var("Shop", "apart")[0].f64(), 1.5);
    assert_eq!(w.int("Shop", "got"), 1);
}

#[test]
fn a_moment_saturates_and_does_not_fail() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    // The time is past the largest moment: so is the sum, held there.
    call(&mut w, "far", &[5]);
    assert_eq!(w.int("Shop", "later"), i64::MAX);
    assert_eq!(w.int("Shop", "seen"), 5 - i64::MAX, "within: exact");
    call(&mut w, "far", &[-5]);
    assert_eq!(w.int("Shop", "seen"), i64::MIN);
    assert_eq!(w.int("Shop", "later"), i64::MAX - 5, "within: exact");
}
