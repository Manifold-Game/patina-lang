//! Rung 10's unique values [A6], as the checker gives them: the auction house checks
//! beside stand-ins for the coin purse and the mail, `a1`, `a2` and `a3` are said
//! word for word, and each rule of the pass is kept and refused.

mod review_sema_support;
use review_sema_support::{Seen, alone, build};

const EXAMPLE: &str = include_str!("../../../examples/scripts/05-auction-house/auction_house.pta");

/// The coin purse (rung 3's).
const PURSE: &str = "pub amount Coins

component CoinPurse {
    sync(owner) var balance: Coins = Coins.zero
    pub fn deposit(coins: Coins) {
        balance.merge(coins)
    }
    pub fn withdraw(amount: int) -> Coins fails AmountError {
        let taken = try balance.split(amount)
        return taken
    }
}
";

/// A mail that pays a player who carries a purse and keeps what it is sent.
const MAIL: &str = "component Mail {
    var parcels: [int: ItemStack] = [:]
    var next = 1
    pub fn send_coins(coins: Coins, to: Player) {
        if let p: Player with CoinPurse = to {
            p.CoinPurse.deposit(coins)
        } else {
            coins.burn(\"mail: no purse\")
        }
    }
    pub fn send_item(item: ItemStack, to: Player) {
        parcels[next] = item
        next += 1
    }
}
";

fn house(src: &str) -> Option<Vec<Seen>> {
    let o = build(&[
        ("scripts/auction_house.pta", src),
        ("scripts/coin_purse.pta", PURSE),
        ("scripts/mail.pta", MAIL),
    ])?;
    Some(o.errors())
}

/// The example checks. What remains is the backend's refusal of requests, which it
/// builds from stage 5 on.
#[test]
fn the_auction_house_checks() {
    let Some(e) = house(EXAMPLE) else { return };
    let codes: Vec<&str> = e.iter().map(|s| s.code).collect();
    assert_eq!(codes, ["P0990"], "{e:#?}");
    assert!(e[0].message.contains("requests aren't built by this backend yet"));
}

/// A mistake's first error, as its `.expect.json` says it, and no other.
fn mistake(name: &str, src: &str, expect: &str) {
    let Some(e) = house(src) else { return };
    let want: serde_json::Value = serde_json::from_str(expect).unwrap();
    assert_eq!(e.len(), 1, "{name}: one error: {e:#?}");
    let got = &e[0];
    assert_eq!(got.file, "scripts/auction_house.pta", "{name}");
    assert_eq!(u64::from(got.line), want["line"].as_u64().unwrap(), "{name}: {got:#?}");
    assert_eq!(got.token, want["token"].as_str().unwrap(), "{name}");
    assert_eq!(got.message, want["message"].as_str().unwrap(), "{name}");
    assert_eq!(got.help, want["help"].as_str().unwrap(), "{name}");
    assert_eq!(got.fix, want["fix"].as_str().unwrap(), "{name}");
}

#[test]
fn a1_a2_a3_word_for_word() {
    mistake(
        "a1",
        include_str!("../../../examples/scripts/05-auction-house/mistakes/a1.pta"),
        include_str!("../../../examples/scripts/05-auction-house/mistakes/a1.expect.json"),
    );
    mistake(
        "a2",
        include_str!("../../../examples/scripts/05-auction-house/mistakes/a2.pta"),
        include_str!("../../../examples/scripts/05-auction-house/mistakes/a2.expect.json"),
    );
    mistake(
        "a3",
        include_str!("../../../examples/scripts/05-auction-house/mistakes/a3.pta"),
        include_str!("../../../examples/scripts/05-auction-house/mistakes/a3.expect.json"),
    );
}

/// The line of the one line of `src` holding `marker`.
fn line_of(src: &str, marker: &str) -> u32 {
    let at: Vec<usize> = src
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains(marker))
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(at.len(), 1, "one line holds {marker}");
    at[0] as u32
}

const RULES: &str = "enum Oops { full }

component Bag {
    var stash: [int: ItemStack] = [:]

    pub fn keep(item: ItemStack) -> int {
        return item.count                         // VANISH
    }
    pub fn spend(item: ItemStack) -> int {
        stash[1] = item
        return item.count                         // USED
    }
    pub fn maybe(item: ItemStack, first: bool) {
        if first { stash[1] = item }
        stash[2] = item                           // MAYBE
    }
    pub fn every(item: ItemStack) {
        for i in 1..3 {
            stash[i] = item                       // EVERY
        }
    }
    pub fn hand(item: ItemStack, to: Player) {
        to.inventory.give(item) ?? return         // BACK
    }
    pub fn hand_or_fail(item: ItemStack, to: Player) fails BagFull {
        try to.inventory.give(item)
    }
    pub fn moved(item: ItemStack) -> int {
        let other = item
        stash[1] = other
        return item.count                         // MOVED
    }
    pub fn read_first(item: ItemStack) -> int {
        let n = item.count
        stash[1] = item
        return n
    }
    pub fn out(id: int) -> ItemStack fails Oops {
        let it = stash.remove(id) ?? fail .full
        return it
    }
    pub fn dropped(id: int) {
        stash.remove(id)                          // DROPPED
    }
    pub fn coins(c: Coins) {
        let part = c.split(2)
        part.burn(\"a\")
        c.burn(\"b\")
    }
    on request grab(player: Player, id: int) {
        let it = stash[id] ?? return              // LOOK
        player.inventory.give(it) ?? return
    }
    on request peek(player: Player, id: int) {
        let it = stash[id] ?? return
        if player.inventory.has_room_for(it) {
            player.tell(\"{it.kind.name}\")
        }
    }
}

pub amount Coins
";

#[test]
fn each_rule() {
    let Some(o) = alone(RULES) else { return };
    let e = o.errors();
    let at = |m: &str| line_of(RULES, m);
    let seen: Vec<(&str, u32, &str)> = e
        .iter()
        .map(|s| (s.code, s.line, s.token.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            ("P0706", at("VANISH"), "return item.count"),
            ("P0721", at("USED"), "item"),
            ("P0722", at("MAYBE"), "item"),
            ("P0723", at("EVERY"), "item"),
            ("P0706", at("BACK"), "return"),
            ("P0721", at("MOVED"), "item"),
            ("P0706", at("DROPPED"), "stash.remove(id)"),
            ("P0720", at("LOOK"), "stash"),
        ],
        "{e:#?}"
    );
    let msg = |i: usize| e[i].message.as_str();
    assert_eq!(msg(0), "`item` would vanish here: it's never given to anyone.");
    assert_eq!(msg(1), "`item` was given to `stash` above, so it can't be used here.");
    assert_eq!(
        e[1].help,
        "Read what you need before handing it over: `let count = item.count` on a line before it."
    );
    assert_eq!(msg(2), "`item` might be gone here: it was given away on one branch above.");
    assert_eq!(
        msg(3),
        "`item` is given on every turn of the loop, but there is only one."
    );
    assert_eq!(msg(5), "`item` was given to `other` above, so it can't be used here.");
    assert_eq!(
        msg(6),
        "`stash.remove(id)` would vanish here: it's never given to anyone."
    );
    assert_eq!(
        msg(7),
        "`stash[id]` only gives a look at the item stack, but `it` is handed to the player below."
    );
    assert_eq!(
        e[7].help,
        "A look can be read, not handed over. Take the item stack out with `stash.remove(id)`. If the run fails, it goes back automatically."
    );
    assert_eq!(e[7].fix, "Use stash.remove(id)");
}

/// A wait ends the run: nothing is held across it.
#[test]
fn nothing_held_across_a_wait() {
    let src = "component Bag {
    var stash: [int: ItemStack] = [:]
    pub fn late(item: ItemStack) {
        wait 1s
        stash[1] = item
    }
}
";
    let Some(o) = alone(src) else { return };
    let e = o.errors();
    let seen: Vec<(&str, u32)> = e.iter().map(|s| (s.code, s.line)).collect();
    assert_eq!(seen, [("P0724", 4)], "{e:#?}");
}
