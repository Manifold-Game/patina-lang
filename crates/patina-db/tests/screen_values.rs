//! Values from a player's screen [A7]: a request's value carries a "from a player's
//! screen" mark until it has been compared with something, and keeping it unchecked
//! in the game's state is P0519, a warning (`patina_sema::screen_values`).

mod review_sema_support;
use review_sema_support::{Out, build, probe};

/// Every P0519: its line (counted from 0), the token it is at and its message.
fn marks(o: &Out) -> Vec<(u32, String, String)> {
    o.build
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0519")
        .map(|d| {
            let text = o.db.file(&d.file).unwrap_or("");
            let at = patina_syntax::LineIndex::new(text).line_col(d.range.start);
            (
                at.line,
                text[d.range.start as usize..d.range.end as usize].to_string(),
                d.message.clone(),
            )
        })
        .collect()
}

/// A number and a place a request carries, kept in a var, an entry of a map var, a
/// list var and a struct, minted, and handed to the mod's own function that keeps
/// it: each said where it is kept.
#[test]
fn a_value_from_the_screen_kept_unchecked_is_said_where_it_is_kept() {
    let Some(o) = build(&[(
        "scripts/p.pta",
        "pub amount Coins

struct Offer {
    price: int
    row: int
}

component Purse {
    sync(owner) var balance: Coins = Coins.zero

    pub fn earn(amount: int) {
        balance.merge(Coins.mint(amount, reason: \"stall\"))
    }

    pub fn earn_checked(amount: int) {
        if amount > 100 { return }
        balance.merge(Coins.mint(amount, reason: \"stall\"))
    }
}

component Stall {
    var price = 0
    var total = 0.0
    var spot: BlockPos? = none
    var offers: [int: int] = [:]
    var history: [int] = []
    var last: Offer? = none

    on request set(player: Player with Purse, p: int, f: float, at: BlockPos, id: int, n: int) {
        price = p
        total += f
        spot = at
        let doubled = p * 2
        offers[id] = doubled
        history.add(p)
        last = Offer(price: n, row: at.z)
        player.Purse.earn(n)
        player.Purse.earn_checked(n)
    }
}
",
    )]) else {
        return;
    };
    o.clean();
    let seen = marks(&o);
    let at: Vec<(u32, &str)> = seen.iter().map(|(l, t, _)| (*l, t.as_str())).collect();
    assert_eq!(
        at,
        vec![
            (30, "p"),
            (31, "f"),
            (32, "at"),
            (34, "id"),
            (34, "doubled"),
            (35, "p"),
            (36, "n"),
            (36, "at"),
            (37, "n"),
        ],
        "{seen:#?}"
    );
    assert_eq!(
        seen[0].2,
        "`p` came from the player's screen and is kept in the component's state without being checked"
    );
    assert_eq!(
        seen[4].2,
        "`doubled` is made from `p`, which came from the player's screen and is kept in the component's state without being checked"
    );
    assert_eq!(
        seen[8].2,
        "`n` came from the player's screen and is handed to `Purse.earn`, which mints an amount of it, without being checked"
    );
}

/// Compared with something before it is kept: a comparison, `min`/`max`, `in`, a
/// condition, a `match` or its guard. Each checks every marked local it reads, from
/// there on.
#[test]
fn a_value_compared_with_something_is_kept_without_a_word() {
    let Some(o) = probe(
        "component Shop {
    var sold = 0
    var row = 0
    var spot: BlockPos? = none
    var level = 0
    var picked = 0
    var shown = 0
    var rows: [int] = []

    on request buy(player: Player, count: int, z: int, at: BlockPos, n: int, k: int, s: int) {
        if count < 1 || count > 10 { return }
        sold += count
        if at.y > 200 { return }
        spot = at
        rows.add(at.z)
        row = min(z, 15)
        if !(n in 0..9) { return }
        level = n
        match k {
            1 => { picked = k }
            else => { picked = 0 }
        }
        let ok = s == 3
        shown = s
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert_eq!(marks(&o), Vec::new());
}

/// The sender is the engine's; a bool, a string, an enum's case and an entity carry
/// no mark; a lookup, a message and a call a value is handed to don't keep it; and
/// a local given an unmarked value loses its mark.
#[test]
fn what_carries_no_mark_and_what_doesnt_keep_one() {
    let Some(o) = probe(
        "component Board {
    sync var who: Player? = none
    var label = \"\"
    var lit_up = false
    var phase = Phase.waiting
    var target: Entity? = none
    var listings: [int: int] = [:]
    var seen = 0
    needs lib: Lib

    on request post(player: Player, text: string, lit: bool, p: Phase, e: Entity, id: int, n: int) {
        who = player
        label = text
        lit_up = lit
        phase = p
        target = e
        let found = listings[id] ?? return
        player.tell(\"Posted {id}, {n}.\")
        let got = lib.risky(n) ?? return
        var m = n
        m = 4
        seen = m + found + got
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert_eq!(marks(&o), Vec::new());
}

/// A handler that isn't a request's, and a function, take values from code, not from
/// a screen: no mark.
#[test]
fn only_a_requests_values_are_marked() {
    let Some(o) = probe(
        "component Gauge {
    var level = 0

    pub fn set(n: int) {
        level = n
    }

    on use(by: Player) {
        set(n: 5)
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert_eq!(marks(&o), Vec::new());
}

/// The auction house's requests (rung 10): `sell` checks its price before keeping
/// it; `buy` only looks its id up. Neither is said. Built with its stand-ins, the
/// coin purse and the mail, as `auction_unique.rs` builds it.
#[test]
fn the_auction_houses_requests_check_what_they_keep() {
    const EXAMPLE: &str =
        include_str!("../../../examples/scripts/05-auction-house/auction_house.pta");
    const PURSE: &str = include_str!("../../../tests/mods/patina-coin/scripts/coin_purse.pta");
    const MAIL: &str = include_str!("fixtures/mail.pta");
    let house = |src: &str| {
        build(&[
            ("scripts/auction_house.pta", src),
            ("scripts/coin_purse.pta", PURSE),
            ("scripts/mail.pta", MAIL),
        ])
    };
    let Some(o) = house(EXAMPLE) else {
        return;
    };
    o.clean();
    assert_eq!(marks(&o), Vec::new());
    // With the price's check taken out, keeping it is said, at the listing.
    let unchecked = EXAMPLE.replace(
        "        if price < 1 { return }      // a tampered client could send anything
",
        "",
    );
    assert_ne!(unchecked, EXAMPLE);
    let o = house(&unchecked).expect("an engine");
    o.clean();
    let seen = marks(&o);
    assert_eq!(seen.len(), 1, "{seen:#?}");
    assert_eq!(seen[0].1, "price");
}
