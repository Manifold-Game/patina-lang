//! Rung 10's lowering, run by the interpreter: a map entry's coins are kept in the
//! entry's own cell (`bank/7`) and come out with the entry; putting an entry where
//! one holds coins fails the run (Q8); a held value's split that asks for too much
//! fails the run saying both numbers (Q1); a player kept in a map is compared by
//! id, and is looked up only in a mod whose vars keep players [A5, A6]. (A struct
//! holding an item stack runs once the item calls have their host, stage 5.)

mod support;

use crate::support::compile;
use patina_interp::world::{PLAYER, World};
use patina_interp::{Trap, Val};

const SRC: &str = "pub amount Coins

struct Lot {
    seller: Player
    price: int
}

component House {
    var bank: [int: Coins] = [:]
    var lots: [int: Lot] = [:]
    var got = 0
    var said = 0

    pub fn deposit(id: int, n: int) {
        bank[id] = Coins.mint(n, reason: \"test\")
    }
    pub fn withdraw(id: int) {
        if let c = bank.remove(id) {
            got = c.value
            c.burn(\"out\")
        } else {
            got = -1
        }
    }
    pub fn pay(n: int, m: int) {
        let coins = Coins.mint(n, reason: \"test\")
        let part = coins.split(m)
        part.burn(\"a\")
        coins.burn(\"b\")
    }
    pub fn close() {
        if let l = lots.remove(1) {
            got = l.price
        }
    }
    on use(by: Player) {
        if let l = lots[1] {
            if l.seller == by { said = 1 } else { said = 2 }
            l.seller.tell(\"yours\")
            return
        }
        lots[1] = Lot(seller: by, price: 7)
    }
}
";

fn call(w: &mut World, name: &str, args: &[i64]) -> Result<Vec<Val>, Trap> {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(&format!("House.{name}"), &vals)
}

#[test]
fn an_entrys_coins_are_in_its_cell() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "deposit", &[7, 40]).unwrap();
    call(&mut w, "deposit", &[8, 2]).unwrap();
    assert_eq!(w.m.host.amounts.cells.get("bank/7"), Some(&40));
    assert_eq!(w.m.host.amounts.cells.get("bank/8"), Some(&2));
    assert_eq!(w.m.host.amounts.holding(), 0, "the runs hold nothing");
    call(&mut w, "withdraw", &[7]).unwrap();
    assert_eq!(w.int("House", "got"), 40, "taken out with the entry");
    assert_eq!(w.m.host.amounts.cells.get("bank/7"), None);
    assert_eq!(w.m.host.amounts.holding(), 0);
    call(&mut w, "withdraw", &[7]).unwrap();
    assert_eq!(w.int("House", "got"), -1, "and the entry is gone");
}

#[test]
fn putting_an_entry_where_one_holds_coins_fails_the_run() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "deposit", &[1, 5]).unwrap();
    let Err(Trap::Fault { reason, .. }) = call(&mut w, "deposit", &[1, 6]) else {
        panic!("the second deposit fails");
    };
    assert_eq!(
        reason,
        "`bank[id]` already holds coins: putting more there would lose them."
    );
    assert_eq!(
        w.m.host.amounts.cells.get("bank/1"),
        Some(&5),
        "the first is kept"
    );
}

#[test]
fn a_held_split_that_asks_too_much_fails_the_run() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "pay", &[5, 2]).unwrap();
    let Err(Trap::Fault { reason, .. }) = call(&mut w, "pay", &[5, 6]) else {
        panic!("asking for six of five fails");
    };
    assert_eq!(reason, "`coins` holds 5 coins and can't give 6.");
}

#[test]
fn a_player_kept_in_a_map_is_compared_by_id() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("House.use", &PLAYER).unwrap();
    w.call("House.use", &PLAYER).unwrap();
    assert_eq!(w.int("House", "said"), 1, "the seller is the player, by id");
    assert!(
        w.m.host.log.iter().any(|e| e.name == "host:Player.tell"),
        "the kept player is told"
    );
    call(&mut w, "close", &[]).unwrap();
    assert_eq!(w.int("House", "got"), 7);
}

fn printed(c: &patina_interp::front::Compiled, name: &str) -> String {
    let f = c
        .module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no `{name}`"));
    patina_ir::print::function(f)
}

#[test]
fn a_player_is_looked_up_only_where_vars_keep_players() {
    let c = compile(SRC);
    assert!(
        printed(&c, "House.use").contains("patina.task.player_again"),
        "a player read from a map is found before they are told"
    );
    let c = compile(
        "component Door {
    on use(by: Player) {
        by.tell(\"hi\")
    }
}
",
    );
    assert!(
        !printed(&c, "Door.use").contains("patina.task.player_again"),
        "a mod that keeps no player has no code for it"
    );
}
