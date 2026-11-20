//! lang-core-4: data types 2, compiled. Each mod is built from strings through every
//! stage against Manifold's real host bundle, and its linked module run on a scripted
//! host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

// ---- I1: maps keyed by entities -------------------------------------------------------

const MARKS: &str = "component Watch {
    var marks: [Entity: int] = [:]
    var seen = 0

    on use(by) {
        seen = marks.count
    }
}
";

/// An entity key whose entity is gone drops out of a map kept in a var as the run
/// reads it (dec:774-775); the rest are found again by their lasting ids, and the map
/// written back holds them alone. A map is written back from its first changed row
/// (dec:796-797): the row before the one dropped keeps its bytes, its stored handle a
/// hint the lasting id corrects; the row after it is written anew.
#[test]
fn a_gone_entity_key_drops_out_of_a_kept_map() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", MARKS)]));
    let mut h = Scripted::new();
    h.server = true;
    // Three keys: lasting ids 1001, 1002 (gone) and 1003, by stale handles.
    let mut start = Bytes::default().uint(3);
    for (handle, id, value) in [(11u64, 1001u64, 5i64), (12, 1002, 6), (13, 1003, 7)] {
        start = start.uint(handle).uint(id).int(value);
    }
    h.parts.insert((4, part("watch")), start.int(0).done());
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let found = match args[0].i64() {
            1001 => Some(111u64),
            1003 => Some(113),
            _ => None,
        };
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(found.is_some()));
        cx.u64(rp + 16, found.unwrap_or(0));
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![patina_interp::Val::I64(100)])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Watch", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("watch"))].clone();
    let want = Bytes::default()
        .uint(2)
        .uint(11)
        .uint(1001)
        .int(5)
        .uint(113)
        .uint(1003)
        .int(7)
        .int(2)
        .done();
    assert_eq!(after, want, "two found again, the gone one left out");
}

// ---- I2: `unique struct` and `destroy()` ----------------------------------------------

const TICKETS: &str = "unique struct Ticket {
    seat: int
}

component Booth {
    var seats: [int: Ticket] = [:]
    var torn = 0

    on use(by) {
        seats[3] = Ticket(seat: 3)
        let t = seats.remove(3) ?? return
        torn += t.seat
        t.destroy()
    }
}
";

/// A map of unique structs is kept, and one taken out and destroyed, through every
/// stage and on a scripted host: the struct of plain values is a row like any other.
#[test]
fn a_unique_struct_in_a_map_is_taken_out_and_destroyed() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("booth.pta", TICKETS)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("booth")), Bytes::default().uint(0).int(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Booth", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("booth"))].clone();
    assert_eq!(
        after,
        Bytes::default().uint(0).int(3).done(),
        "taken out, torn"
    );
}

#[test]
fn where_a_unique_struct_is_kept() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "booth.pta",
            "unique struct Ticket {
    seat: int
}

component Booth {
    var held: Ticket? = none
}
",
        )],
    );
    let errs: Vec<&str> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    // Not in a plain var: nothing would take it out, so reading it would copy it.
    assert_eq!(errs, ["P0407"], "{:#?}", b.diagnostics);
}
