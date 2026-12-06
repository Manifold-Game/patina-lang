//! Rung 10 (the auction house): each rule it brings, as the checker gives it.
//!
//! - `break` and `continue` [M8], and where they may not stand.
//! - Indexing a list is refused with the words the parser used to say.
//! - Moments, players compared, an amount against a number, failing with values.
//! - Requests' signatures [A7]; `look` is the prelude's (Q7); a held value's split
//!   (Q1); a count with decimals [a2].

mod review_sema_support;
use review_sema_support::{Out, probe};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

/// In every kind of loop, and as the way out of a `??` or a `match` arm.
#[test]
fn break_and_continue_in_loops() {
    let Some(o) = probe(
        "component Loops {
    needs lib: Lib
    var total = 0
    var phase = Phase.waiting
    on use(by: Player) {
        for i in 1..9 {
            if i == 2 { continue }
            if i == 5 { break }
            let n = lib.risky(i) ?? continue
            let m = lib.risky(n) ?? break
            total += m
        }
        for n in [1, 2] {
            match phase {
                .waiting => continue
                else => break
            }
        }
        while total > 0 {
            total -= 1
            if total == 3 { break }
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

/// Outside a loop, inside a `defer` (whose loop is not its own), and reaching out of
/// `server { }`.
#[test]
fn where_break_and_continue_may_not_stand() {
    let Some(o) = probe(
        "component Loops {
    sync var total = 0
    on use(by: Player) {
        break
        for i in 1..3 {
            defer {
                continue
            }
        }
    }
    predicted on press(@game:cast) {
        for i in 1..3 {
            server {
                break
            }
        }
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    assert_eq!(
        seen(&o),
        [
            ("P0919", 4, "break".to_string()),
            ("P0816", 7, "continue".to_string()),
            ("P0919", 14, "break".to_string()),
        ]
    );
    assert_eq!(
        e[0].message,
        "`break` belongs inside a loop, and this isn't in one"
    );
    assert_eq!(
        e[2].message,
        "`break` can't reach out of `server { }` to the loop around it"
    );
}

/// A `while` with a `break` in it can end: the endless-loop rule says nothing.
#[test]
fn a_while_with_a_break_can_end() {
    let Some(o) = probe(
        "component Loops {
    var n = 0
    on use(by: Player) {
        while true {
            n += 1
            if n > 3 { break }
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

/// `now()` is a moment; a moment and a time make a moment, two moments a time, and
/// moments compare [A8].
#[test]
fn moments() {
    let Some(o) = probe(
        "component Clock {
    let listing_time = 24h
    var ends_at: Moment
    var left = 0s
    var late = false
    on use(by: Player) {
        ends_at = now() + listing_time
        left = ends_at - now()
        late = now() >= ends_at
        let wrong: int = now()
        let also = ends_at + 5
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0301", 10, "now()".to_string()),
            ("P0311", 11, "5".to_string()),
        ]
    );
}

/// Two players compare by who they are; an amount compares with a plain number, as
/// does another entity's, read as how much it holds [O7].
#[test]
fn players_and_amounts_compare() {
    let Some(o) = probe(
        "pub amount Coins

component Purse {
    sync(owner) var balance: Coins = Coins.zero
    pub fn rich() -> bool => balance > 10
}

component Stall {
    var seller_paid = false
    on use(by: Player with Purse) {
        if by == by && by.Purse.balance >= 5 {
            seller_paid = true
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

/// A function may fail with an enum whose cases carry values; `fail` builds the
/// case, and a `match` names its values [A1, A3].
#[test]
fn failing_with_values() {
    let Some(o) = probe(
        "enum BuyError { gone, too_poor(need: int), bag_full }

component Shop {
    var said = 0
    pub fn buy(price: int, coins: int) -> int fails BuyError {
        if price < 0 { fail .gone }
        if coins < price { fail .too_poor(price) }
        return price
    }
    on use(by: Player) {
        match buy(5, coins: 3) {
            n: int => { said = n }
            .gone => { said = -1 }
            .too_poor(need) => { said = need }
            .bag_full => { said = -2 }
        }
        said = buy(1, coins: 2) ?? 0
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

/// The prelude's items: a stack's kind and count, a kind's name, `take`, and
/// `give`, which can fail and must be handled [A1, A6].
#[test]
fn items_in_the_prelude() {
    let Some(o) = probe(
        "component Bag {
    var n = 0
    on use(by: Player) {
        let item = by.inventory.take(0) ?? return
        n = item.count
        by.tell(\"{item.kind.name}\")
        if by.inventory.has_room_for(item) {
            n += 1
        }
        by.inventory.give(item) ?? return
        by.inventory.give(item)
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!((e[0].code, e[0].line), ("P0703", 11));
}

/// Indexing a list: built since lang-core-2 (a `T?`, none past the end).
#[test]
fn indexing_a_list_is_built() {
    let Some(o) = probe(
        "component C {
    on use(by: Player) {
        let foes = world.all(C)
        let x = foes[2]
    }
}
",
    ) else {
        return;
    };
    // Built since lang-core-2: `foes[2]` is a `C?`, none past the list's end.
    o.clean();
}

/// The interpreter's front end over Manifold's prelude with no host's fail codes
/// (`Fail`'s one case `other`).
fn manifold_front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}

/// What the checker alone says of `src` (the interpreter's front end, with the
/// Manifold prelude), as (code, line, token, message): for what the backend builds
/// from stage 5 on (maps, requests), where a whole build would stop there.
fn checked(src: &str) -> Vec<(&'static str, u32, String, String)> {
    let index = patina_syntax::LineIndex::new(src);
    manifold_front()
        .diagnostics(src)
        .into_iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                index.line_col(d.range.start).line,
                src[d.range.start as usize..d.range.end as usize].to_string(),
                d.message.clone(),
            )
        })
        .collect()
}

/// A request's sender first, then values of each kind a request carries [A7]; a
/// sender with no type written is a player.
#[test]
fn requests() {
    let e = checked(
        "enum Side { bid, ask }

component Stall {
    var last = 0
    on request offer(player: Player, slot: int, price: float, firm: bool, note: string, side: Side) {
        last = slot
        if firm { player.tell(\"ok\") }
    }
    on request cancel(who) {
        last = 0
        who.tell(\"cancelled\")
    }
}
",
    );
    assert!(e.is_empty(), "{e:#?}");
}

/// What a request can't be: a sender that is not a player, a value of a kind it
/// does not carry or with no type, no sender at all, and `predicted`.
#[test]
fn what_a_request_is_not() {
    let e = checked(
        "struct Pt { x: int }
enum Hit { at(n: int), miss }

component Stall {
    on request a(slot: int) { }
    on request b(player: Player, p: Pt) { }
    on request c(player: Player, h: Hit) { }
    on request d(player: Player, n) { }
    on request e() { }
    predicted on request f(player: Player) { }
}
",
    );
    let seen: Vec<(&str, u32, &str)> = e.iter().map(|(c, l, t, _)| (*c, *l, t.as_str())).collect();
    assert_eq!(
        seen,
        [
            ("P0513", 5, "int"),
            ("P0512", 6, "Pt"),
            ("P0512", 7, "Hit"),
            ("P0512", 8, "n"),
            ("P0513", 9, "request e"),
            ("P0830", 10, "predicted"),
        ],
        "{e:#?}"
    );
    assert_eq!(
        e[0].3,
        "a request's first value is the player who sent it: `on request a(player: Player, …)`"
    );
    assert_eq!(
        e[1].3,
        "a request's values are numbers, bools, strings, enum cases, optionals of those, places, entities and data records in this compiler"
    );
    assert_eq!(e[3].3, "a request's value says what it is: `n: int`");
}

/// `look` is the prelude's word: a mod's function takes what it is given (Q7), so
/// a body that only reads the parameter lets it vanish, and says so too.
#[test]
fn look_is_the_preludes() {
    let e = checked(
        "component Bag {
    fn peek(stack: look ItemStack) -> int => stack.count
}
",
    );
    let seen: Vec<(&str, u32, &str)> = e.iter().map(|(c, l, t, _)| (*c, *l, t.as_str())).collect();
    assert_eq!(
        seen,
        [("P0918", 2, "look"), ("P0706", 2, "stack.count")],
        "{e:#?}"
    );
}

/// A split of a value the run holds can't fail with `AmountError`; a split of a
/// var still can, and must be handled (Q1).
#[test]
fn split_of_a_held_value() {
    let Some(o) = probe(
        "pub amount Coins

component Purse {
    var balance: Coins = Coins.zero
    pub fn pay(n: int) -> Coins fails AmountError {
        let taken = try balance.split(n)
        let part = taken.split(1)
        part.burn(\"test\")
        return taken
    }
    pub fn rough(n: int) -> Coins {
        let taken = balance.split(n)
        return taken
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let seen: Vec<(&str, u32)> = e.iter().map(|x| (x.code, x.line)).collect();
    assert_eq!(seen, [("P0703", 12)], "{e:#?}");
}

/// A count with decimals given to an amount [a2]: said at the operand that brings
/// them, with an example when that is a fraction of an int.
#[test]
fn a_count_with_decimals() {
    let Some(o) = probe(
        "pub amount Coins

component Fees {
    let fee = 0.05
    let half = 0.5
    var balance: Coins = Coins.zero
    pub fn take(price: int) -> Coins fails AmountError {
        let paid = try balance.split(price)
        let cut = paid.split(price * fee)
        cut.burn(\"fee\")
        let other = paid.split(price * half)
        other.burn(\"half\")
        let third = paid.split(price * 1.5)
        third.burn(\"third\")
        let made = Coins.mint(price * fee, reason: \"made\")
        paid.merge(made)
        return paid
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let seen: Vec<(&str, u32, &str)> = e
        .iter()
        .map(|x| (x.code, x.line, x.token.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            ("P0330", 9, "fee"),
            ("P0330", 11, "half"),
            ("P0330", 13, "1.5"),
            ("P0330", 15, "fee"),
        ],
        "{e:#?}"
    );
    assert_eq!(
        e[0].message,
        "`price * fee` can have decimals (5% of 50 is 2.5), but coins split into whole numbers."
    );
    assert_eq!(
        e[0].help,
        "Say how to round it: `round(…)`, `floor(…)` or `ceil(…)`."
    );
    assert_eq!(e[0].fix, "Wrap in round()");
    assert_eq!(
        e[1].message, "`price * half` can have decimals, but coins split into whole numbers.",
        "a half of a round number is whole first, so no example is given"
    );
    assert_eq!(
        e[2].message, "`price * 1.5` can have decimals, but coins split into whole numbers.",
        "a number written out is no setting: no example"
    );
    assert_eq!(
        e[3].message,
        "`price * fee` can have decimals (5% of 50 is 2.5), but coins are whole numbers."
    );
}
