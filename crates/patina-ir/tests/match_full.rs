//! lang-core-1, item 1: `match` in full (C18), run by the interpreter. Literal
//! patterns over ints, bools and strings; a name for the whole value; patterns inside
//! a case's values (literals, cases, cases with values of their own); `where` on any
//! arm but `else`; `Entity with X` and `Player with X` arms; and a guarded arm whose
//! code waits.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

fn call(w: &mut World, q: &str, args: &[i64]) -> i64 {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(q, &vals).unwrap()[0].i64()
}

const LITERALS: &str = "component Lit {
    fn of(n: int) -> int => match n {
        0 => 100
        -1 => 101
        -9223372036854775808 => 102
        9223372036854775807 => 103
        else => 104
    }

    fn named(n: int) -> int => match n {
        3 => 0
        big where big > 10 => big * 2
        small => small - 1
    }

    fn flag(b: bool) -> int => match b {
        true => 1
        false => 2
    }

    fn word(n: int) -> string {
        if n == 0 { return \"north\" }
        if n == 1 { return \"south\" }
        return \"\"
    }

    fn dir(n: int) -> int => match word(n) {
        \"north\" => 1
        \"south\" => 2
        \"\" => 3
        else => 4
    }

    fn checked(n: int) -> bool => n > 5

    fn either(n: int) -> int => match checked(n) {
        true => 10
        else => 20
    }
}
";

#[test]
fn literal_arms_take_their_values() {
    let c = compile(LITERALS);
    let mut w = World::new(&c);
    for (n, want) in [
        (0, 100),
        (-1, 101),
        (i64::MIN, 102),
        (i64::MAX, 103),
        (1, 104),
        (-2, 104),
    ] {
        assert_eq!(call(&mut w, "Lit.of", &[n]), want, "of({n})");
    }
    for (n, want) in [(3, 0), (11, 22), (10, 9), (-5, -6)] {
        assert_eq!(call(&mut w, "Lit.named", &[n]), want, "named({n})");
    }
    for (b, want) in [(true, 1), (false, 2)] {
        let got = w.call("Lit.flag", &[Val::I32(i32::from(b))]).unwrap();
        assert_eq!(got[0].i64(), want, "flag({b})");
    }
    for (n, want) in [(0, 1), (1, 2), (2, 3)] {
        assert_eq!(call(&mut w, "Lit.dir", &[n]), want, "dir({n})");
    }
    for (n, want) in [(6, 10), (5, 20)] {
        assert_eq!(call(&mut w, "Lit.either", &[n]), want, "either({n})");
    }
}

const NESTED: &str = "enum Speed { slow, fast }
enum Inner { inner(x: int, y: int), empty }
enum Move {
    go(speed: Speed, steps: int)
    wrap(inside: Inner, tag: string)
    stop
}

component Walk {
    fn make(n: int) -> Move {
        if n == 0 { return .go(.fast, steps: 3) }
        if n == 1 { return .go(.slow, steps: 3) }
        if n == 2 { return .go(.fast, steps: 7) }
        if n == 3 { return .wrap(.inner(4, y: 5), tag: \"a\") }
        if n == 4 { return .wrap(.inner(4, y: 6), tag: \"b\") }
        if n == 5 { return .wrap(.empty, tag: \"a\") }
        return .stop
    }

    fn walk(n: int) -> int => match make(n) {
        .go(.fast, 3) => 1
        .go(.slow, steps) => 10 + steps
        .go(speed: .fast, steps: s) where s > 5 => 20 + s
        .go(_, _) => 2
        .wrap(.inner(x, 5), \"a\") => 30 + x
        .wrap(.inner(x, y), tag) where tag == \"b\" => 40 + x + y
        .wrap(.empty, _) => 50
        .wrap(_, _) => 3
        .stop => 4
    }
}
";

#[test]
fn patterns_inside_a_cases_values_test_and_name_them() {
    let c = compile(NESTED);
    let mut w = World::new(&c);
    // n == 4: `.inner(4, 6)` with tag "b" is 40 + 4 + 6; n == 5 is `.empty`.
    for (n, want) in [(0, 1), (1, 13), (2, 27), (3, 34), (4, 50), (5, 50), (6, 4)] {
        assert_eq!(call(&mut w, "Walk.walk", &[n]), want, "walk({n})");
    }
}

const FAILING: &str = "enum Why { short, busy }

component Shop {
    var got = 0

    fn take(n: int) -> int fails Why {
        if n < 0 { fail .short }
        if n == 0 { fail .busy }
        return n
    }

    pub fn buy(n: int) {
        got = match take(n) {
            k: int where k > 100 => 3
            k: int => k
            .short => -1
            else => -2
        }
    }
}
";

#[test]
fn a_where_on_a_success_arm_is_read() {
    let c = compile(FAILING);
    for (n, want) in [(500, 3), (7, 7), (-3, -1), (0, -2)] {
        let mut w = World::new(&c);
        w.call("Shop.buy", &[Val::I64(n)]).unwrap();
        assert_eq!(w.int("Shop", "got"), want, "buy({n})");
    }
}

const ENTITIES: &str = "component Effects {
    var level = 0
}
component Enemy {
    var hp = 0
}
component Purse {
    var coins = 0
}

component Look {
    fn of(target: Entity) -> int => match target {
        who: Player with Purse => 1
        Player => 2
        foe: Entity with Effects, Enemy => 3
        Entity with Effects => 4
        e where e == target => 5
        else => 6
    }
}
";

#[test]
fn entity_arms_test_what_it_carries() {
    let c = compile(ENTITIES);
    // Handles 10 and 11 are players' bodies; 11 carries a purse. 20 carries
    // effects and an enemy, 21 effects alone, 30 nothing.
    for (handle, want) in [(10, 2), (11, 1), (20, 3), (21, 4), (30, 5)] {
        let mut w = World::new(&c);
        w.m.host.players = Box::new(|h| (h == 10 || h == 11).then_some((h, 1, h)));
        w.m.host.has = Box::new(|comp, h| match comp {
            "Purse" => h == 11,
            "Effects" => h == 20 || h == 21,
            "Enemy" => h == 20,
            _ => false,
        });
        let got = w
            .call("Look.of", &[Val::I64(handle), Val::I64(handle)])
            .unwrap();
        assert_eq!(got[0].i64(), want, "of({handle})");
    }
}

const WAITING: &str = "enum Seen { picked(kind: int, amount: int), other }

component Book {
    var arm = 0

    fn seen(n: int) -> Seen {
        if n == 0 { return .picked(1, amount: 20) }
        if n == 1 { return .picked(1, amount: 5) }
        return .other
    }

    pub fn go(n: int) {
        match seen(n) {
            .picked(_, a) where a > 10 => {
                wait 1s
                arm = 1
            }
            .picked(1, _) => {
                wait 1s
                arm = 2
            }
            else => { arm = 3 }
        }
    }
}
";

#[test]
fn a_guarded_arm_that_waits_reads_its_guard_and_resumes_in_it() {
    let c = compile(WAITING);
    for (n, want) in [(0, 1), (1, 2), (2, 3)] {
        let mut w = World::new(&c);
        if let Some(id) = w.start("Book.go", &[Val::I64(n)]).unwrap() {
            assert_eq!(w.int("Book", "arm"), 0, "go({n}) waits first");
            let _ = id;
            w.advance(40).unwrap();
        }
        assert_eq!(w.int("Book", "arm"), want, "go({n})");
    }
}

fn said(src: &str) -> String {
    patina_interp::front::render(src, &crate::support::diagnostics(src))
}

/// What the checker says of patterns it can't take, and of matches that don't
/// cover their values [C18].
#[test]
fn what_a_match_in_full_refuses() {
    let src = "enum Speed { slow, fast }
enum Move { go(speed: Speed, steps: int), stop }
component Bad {
    fn a(n: int) -> int => match n {
        1 => 1
        2 => 2
    }
    fn b(flag: bool) -> int => match flag {
        true => 1
    }
    fn c(flag: bool) -> int => match flag {
        true where flag => 1
        false => 2
    }
    fn d(m: Move) -> int => match m {
        .go(.fast, _) => 1
        .stop => 2
    }
    fn e(m: Move) -> int => match m {
        .go(.quick, _) => 1
        .go(_, \"x\") => 2
        .go(_, 1.5) => 3
        else => 4
    }
    fn f(n: int) -> int => match n {
        \"one\" => 1
        else where n > 2 => 2
        else => 3
    }
    fn g(s: Speed) -> int => match s {
        3 => 1
        else => 2
    }
    fn h(x: float) -> int => match x {
        else => 1
    }
    fn i(n: int) -> int => match n {
        all => 1
        2 => 2
    }
    fn j(n: int?) -> int => match n {
        none => 1
        else => 2
    }
}
";
    let got = said(src);
    let want = [
        "P0712 this match needs `else`: `n` can be any int",
        "P0712 this match doesn't cover `false`",
        "P0712 this match doesn't cover `true`",
        "P0712 this match doesn't cover `.go`",
        "P0207 `Speed` has no case `quick`",
        "P0711 this value is an int, so it can't be a string",
        "P0711 this value is an int, so it can't be a float",
        "P0711 this value is an int, so it can't be a string",
        "P0717 `else` takes whatever the arms above leave, so it has no `where`",
        "P0711 `s` is a Speed, so an arm can't be a literal",
        "P0903 this compiler matches on an enum, an entity, an int, a bool, a string or a call that can fail, and this is a float",
        "P0713 this arm can never run: the `else` above takes everything left",
    ];
    for w in want {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    // A value that may be none is matched with `none =>` (dec:235).
    assert!(!got.contains("41:"), "{got}");
}

const NONE: &str = "enum Phase { waiting, playing }
enum Hit { at(x: int), miss }

component Opt {
    var out = 0

    fn phase(n: int) -> Phase? {
        if n == 0 { return none }
        if n == 1 { return .waiting }
        return .playing
    }

    fn count(n: int) -> int? {
        if n < 0 { return none }
        return n
    }

    fn hit(n: int) -> Hit? {
        if n == 0 { return none }
        if n == 1 { return .miss }
        return .at(n)
    }

    pub fn go(n: int) {
        out = match phase(n) {
            none => 1
            .waiting => 2
            .playing => 3
        }
        out += 10 * match count(n - 1) {
            none => 9
            0 => 1
            v where v > 5 => 7
            v => v + 2
        }
        let h = hit(n)
        out += 1000 * match h {
            .at(x) where x > 3 => 4
            .at(_) => 3
            .miss => 2
            none => 1
        }
        out += 10000 * match h {
            none => 1
            else => 2
        }
    }
}
";

/// `none =>` over a value that may be none: the arms match what is inside, a name
/// takes every value inside but not none, and `else` takes none too [dec:235].
#[test]
// Each term of a result is one of its digits: `10 * 1` is the tens digit, 1.
#[allow(clippy::identity_op)]
fn none_is_an_arm_of_a_value_that_may_be_none() {
    let c = compile(NONE);
    for (n, want) in [
        (0, 1 + 10 * 9 + 1000 + 10000),
        (1, 2 + 10 * 1 + 2000 + 20000),
        (2, 3 + 10 * 3 + 3000 + 20000),
        (9, 3 + 10 * 7 + 4000 + 20000),
    ] {
        let mut w = World::new(&c);
        w.call("Opt.go", &[Val::I64(n)]).unwrap();
        assert_eq!(w.int("Opt", "out"), want, "go({n})");
    }
}

#[test]
fn what_none_refuses() {
    let src = "enum Phase { waiting, playing }
component Bad {
    fn a(p: Phase?) -> int => match p {
        .waiting => 1
        .playing => 2
    }
    fn b(p: Phase) -> int => match p {
        none => 0
        else => 1
    }
    fn c(n: int?) -> int => match n {
        v => v
        none => 0
        none => 1
    }
}
";
    let got = said(src);
    for w in [
        "3:31 P0712 this match doesn't cover `none`",
        "8:9 P0718 `p` is a Phase, which is always there: it has no `none`",
        "14:9 P0713 this arm can never run: `none` is matched by an arm above",
    ] {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    assert!(
        !got.contains("12:"),
        "a name takes what is inside, not none: {got}"
    );
}
