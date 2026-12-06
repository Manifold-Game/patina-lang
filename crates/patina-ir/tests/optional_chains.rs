//! An optional chain gives an optional [F11, T8]; an entity is asked for a component
//! with `x.Name?`, `x.Name?.f()` and `if let c = x.Name` [C2]; a var keeps a
//! component (`var kept: Purse? = none`) [M1]; and a case that carries no values
//! compares with `==` beside cases that do [A3]. Run by the interpreter.

mod support;

use crate::support::{compile, diagnostics};
use patina_interp::world::{PLAYER, World};

const CHAINS: &str = "struct Inner {
    points: int
}

struct Score {
    inner: Inner
    best: int

    fn doubled() -> int => inner.points * 2

    fn bonus() -> int? {
        if inner.points > 3 { return inner.points + 1 }
        return none
    }
}

component Keep {
    var score: Score? = none
    var out = 0

    pub fn set(points: int) {
        score = Score(inner: Inner(points: points), best: 9)
    }

    pub fn go() {
        let p = score?.inner.points
        let d = score?.doubled()
        let b = score?.bonus()
        let best = score?.best ?? 0
        out = (p ?? -1) * 1000 + (d ?? -3) * 10 + (b ?? -2) * 100000 + best
    }
}
";

#[test]
fn an_optional_chain_gives_an_optional_and_goes_on_to_its_end() {
    let c = compile(CHAINS);
    let mut w = World::new(&c);
    // No score: every chain is none.
    w.call("Keep.go", &[]).unwrap();
    assert_eq!(w.int("Keep", "out"), -1000 - 30 - 200_000);
    // A score of 4: `.inner.points` read through, `doubled()` called, and `bonus()`
    // (an `int?` itself) not wrapped again.
    w.call("Keep.set", &[patina_interp::Val::I64(4)]).unwrap();
    w.call("Keep.go", &[]).unwrap();
    assert_eq!(w.int("Keep", "out"), 4000 + 80 + 500_000 + 9);
    // A score of 2: `bonus()` gives none, so the chain does.
    w.call("Keep.set", &[patina_interp::Val::I64(2)]).unwrap();
    w.call("Keep.go", &[]).unwrap();
    assert_eq!(w.int("Keep", "out"), 2000 + 40 - 200_000 + 9);
}

#[test]
fn what_a_chain_does_not_take() {
    let src = "struct Inner {
    points: int
}

struct Score {
    inner: Inner
}

component Keep {
    var score: Score? = none
    var out = 0

    pub fn go() {
        let a = (score?.inner).points
        let b = out?.count
    }
}
";
    let d = diagnostics(src);
    let codes: Vec<_> = d.iter().map(|d| (d.code, d.range)).collect();
    // A chain in parentheses ends there: what it gives might be none.
    assert!(d.iter().any(|d| d.code == "P0329"), "{codes:?}");
    // `?.` on a value that is always there.
    assert!(d.iter().any(|d| d.code == "P0327"), "{codes:?}");
}

const PURSES: &str = "component Purse {
    var coins = 0

    pub fn add(n: int) {
        coins += n
    }
}

component Trap {
    var out = 0
    var kept: Purse? = none

    pub fn touch(p: Player) {
        if let purse = p.Purse {
            purse.add(1)
            out += 1
        }
        p.Purse?.add(10)
        kept = p.Purse?
        if let k = kept {
            k.add(100)
            out += 1000
        }
    }
}
";

#[test]
fn an_entity_is_asked_for_a_component_it_may_not_carry() {
    let c = compile(PURSES);
    for (carries, out, coins) in [(true, 1001, 111), (false, 0, 0)] {
        let mut w = World::new(&c);
        w.m.host.has = Box::new(move |comp, _| comp == "Purse" && carries);
        w.call("Trap.touch", &PLAYER).unwrap();
        assert_eq!(w.int("Trap", "out"), out, "carries a purse: {carries}");
        assert_eq!(w.int("Purse", "coins"), coins, "carries a purse: {carries}");
        // Each ask is of the player's body.
        let asked: Vec<_> =
            w.m.host
                .log
                .iter()
                .filter(|e| e.name == "patina.has.Purse")
                .collect();
        assert_eq!(asked.len(), 3, "{asked:?}");
        assert!(asked.iter().all(|e| e.args == vec![PLAYER[3]]), "{asked:?}");
    }
}

#[test]
fn a_var_keeps_a_component_only_as_an_optional_of_a_component_there_is() {
    let src = "component Purse {
    var coins = 0
}

component Keep {
    var a: Purse
    var b: Pruse? = none
}
";
    let d = diagnostics(src);
    let got: Vec<_> = d.iter().map(|d| (d.code, d.message.as_str())).collect();
    assert!(
        got.iter()
            .any(|(c, m)| *c == "P0407" && m.contains("`Purse?`")),
        "{got:?}"
    );
    assert!(
        got.iter()
            .any(|(c, m)| *c == "P0201" && m.contains("`Pruse`")),
        "{got:?}"
    );
}

const REASONS: &str = "enum BuyError { gone, own_listing, too_poor(need: int), bag_full }

component Shop {
    var out = 0

    fn reason(n: int) -> BuyError {
        if n == 0 { return .gone }
        if n == 1 { return .too_poor(5) }
        return .bag_full
    }

    pub fn go(n: int) {
        let r = reason(n)
        out = 0
        if r == .gone { out += 1 }
        if r != .gone { out += 10 }
        if BuyError.bag_full == r { out += 100 }
    }
}
";

#[test]
fn a_case_without_values_compares_beside_cases_with_values() {
    let c = compile(REASONS);
    for (n, want) in [(0, 1), (1, 10), (2, 110)] {
        let mut w = World::new(&c);
        w.call("Shop.go", &[patina_interp::Val::I64(n)]).unwrap();
        assert_eq!(w.int("Shop", "out"), want, "go({n})");
    }
}

#[test]
fn a_case_with_values_and_two_values_still_do_not_compare() {
    let src = "enum BuyError { gone, too_poor(need: int) }

component Shop {
    fn same(a: BuyError, b: BuyError) -> bool => a == b
    fn poor(a: BuyError) -> bool => a == .too_poor(5)
}
";
    let d = diagnostics(src);
    let codes: Vec<_> = d.iter().filter(|d| d.code == "P0903").collect();
    assert_eq!(codes.len(), 2, "{d:?}");
}
