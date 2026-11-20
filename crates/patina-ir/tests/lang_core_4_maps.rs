//! lang-core-4 I1: maps written out with entries, and keyed by entities, run by the
//! interpreter.

use patina_interp::Val;
use patina_interp::front::{compile, diagnostics};
use patina_interp::world::World;

const SRC: &str = "component Board {
    var marks: [Entity: int] = [:]
    var got = 0
    var n = 0
    var order = 0

    pub fn mark(e: Entity, by: int) {
        marks[e, or: 0] += by
    }

    pub fn read(e: Entity) {
        got = marks[e] ?? -1
        n = marks.count
    }

    pub fn written() {
        let m = [1: 10, 2: 20, 1: 30]
        n = m.count
        got = m[1] ?? -1
        order = 0
        for k, v in m {
            order = order * 100 + k * 10 + v div 10
        }
    }

    pub fn typed() {
        let m: [string: float] = [\"a\": 1, \"b\": 2.5]
        got = round((m[\"b\"] ?? 0.0) * 2.0)
        n = m.count
    }
}
";

fn call(w: &mut World, name: &str, args: &[Val]) {
    w.call(&format!("Board.{name}"), args).unwrap();
}

/// An entity: its handle and its lasting id.
fn entity(handle: i64, id: i64) -> [Val; 2] {
    [Val::I64(handle), Val::I64(id)]
}

#[test]
fn a_map_written_out_puts_its_entries_in_order() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "written", &[]);
    // `1: 30` replaced `1: 10` and kept its first place.
    assert_eq!(w.int("Board", "n"), 2);
    assert_eq!(w.int("Board", "got"), 30);
    assert_eq!(w.int("Board", "order"), 1322);
    call(&mut w, "typed", &[]);
    assert_eq!(w.int("Board", "got"), 5, "the wanted type types the values");
    assert_eq!(w.int("Board", "n"), 2);
}

#[test]
fn an_entity_key_is_found_by_its_lasting_id() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    let [h, id] = entity(5, 50);
    call(&mut w, "mark", &[h, id, Val::I64(2)]);
    // The same entity with another run's handle: the same key.
    let [h2, id2] = entity(9, 50);
    call(&mut w, "mark", &[h2, id2, Val::I64(3)]);
    let [h3, id3] = entity(6, 60);
    call(&mut w, "mark", &[h3, id3, Val::I64(1)]);
    let [h, id] = entity(1, 50);
    call(&mut w, "read", &[h, id]);
    assert_eq!(w.int("Board", "got"), 5);
    assert_eq!(w.int("Board", "n"), 2);
    let [h, id] = entity(1, 70);
    call(&mut w, "read", &[h, id]);
    assert_eq!(w.int("Board", "got"), -1);
}

#[test]
fn what_a_map_written_out_may_hold() {
    // Keys a map may have; a float is none.
    let diags = diagnostics(
        "component T {
    fn f() {
        let m = [1.5: 1]
    }
}
",
    );
    assert!(diags.iter().any(|d| d.code == "P0920"), "{diags:?}");
    // An entity key is one.
    let diags = diagnostics(
        "component T {
    var m: [Entity: string] = [:]
    fn f(e: Entity) {
        m[e] = \"seen\"
        let n = [e: 1]
    }
}
",
    );
    assert!(diags.iter().all(|d| d.code != "P0920"), "{diags:?}");
}

// ---- I2: `unique struct` and `destroy()` ----------------------------------------------

/// The codes `src` gives, in order.
fn codes(src: &str) -> Vec<&'static str> {
    diagnostics(src)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect()
}

const TICKETS: &str = "unique struct Ticket {
    seat: int
}

component Booth {
    var seats: [int: Ticket] = [:]
    var sold = 0
    var torn = 0

    pub fn sell(seat: int) {
        seats[seat] = Ticket(seat: seat)
        sold += 1
    }

    pub fn tear(seat: int) {
        let t = seats.remove(seat) ?? return
        torn += t.seat
        t.destroy()
    }
}
";

#[test]
fn a_unique_struct_is_kept_handed_over_and_destroyed() {
    assert_eq!(codes(TICKETS), Vec::<&str>::new());
    let c = compile(TICKETS);
    let mut w = World::new(&c);
    w.call("Booth.sell", &[Val::I64(7)]).unwrap();
    w.call("Booth.sell", &[Val::I64(9)]).unwrap();
    w.call("Booth.tear", &[Val::I64(7)]).unwrap();
    assert_eq!(w.int("Booth", "sold"), 2);
    assert_eq!(w.int("Booth", "torn"), 7);
}

#[test]
fn a_unique_struct_is_held_as_coins_are() {
    let with = |body: &str| {
        format!(
            "unique struct Ticket {{
    seat: int
}}

component Booth {{
    var seats: [int: Ticket] = [:]

    pub fn go() {{
{body}
    }}
}}
"
        )
    };
    // Copied: used after it was handed over.
    let twice = with("        let t = Ticket(seat: 1)\n        seats[1] = t\n        seats[2] = t");
    assert_eq!(codes(&twice), ["P0721"]);
    // Never handed on: it would vanish.
    let lost = with("        let t = Ticket(seat: 1)");
    assert!(!codes(&lost).is_empty(), "an unspent ticket is an error");
    // Destroyed: spent.
    let spent = with("        let t = Ticket(seat: 1)\n        t.destroy()");
    assert_eq!(codes(&spent), Vec::<&str>::new());
    // A plain struct has no `destroy`.
    let plain = "struct Seat {
    n: int
}

component Booth {
    pub fn go() {
        let s = Seat(n: 1)
        s.destroy()
    }
}
";
    assert!(!codes(plain).is_empty(), "a plain struct isn't destroyed");
    // One that holds an item stack isn't destroyed: the stack is handed on.
    let holds = "unique struct Parcel {
    item: ItemStack
}

component Post {
    var kept: [int: Parcel] = [:]

    pub fn go() {
        let p = kept.remove(1) ?? return
        p.destroy()
    }
}
";
    assert_eq!(codes(holds).first().copied(), Some("P0727"));
}
