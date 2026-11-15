//! Rung 10 (the auction house): each rule it brings, as the checker gives it.
//!
//! - `break` and `continue` [M8], and where they may not stand.
//! - Indexing a list is refused with the words the parser used to say.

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

/// Indexing a list: the parser reads it now, and the checker says what the parser
/// said, at the same `[`.
#[test]
fn indexing_a_list_is_not_built() {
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
    let e = o.only();
    assert_eq!((e.line, e.token.as_str()), (4, "["));
    assert_eq!(
        e.message,
        "indexing a list isn't built in this compiler yet: `first` and `last` are"
    );
}
