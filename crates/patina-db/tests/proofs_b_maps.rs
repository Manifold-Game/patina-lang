//! Proofs of decided rules of maps (decision-proofs, unit r4/proofs-b), compiled: a
//! player key persists while the player is offline, a map's order is what a replay
//! sees, only a mod with maps carries the map functions, and a struct's thing field
//! kept in a var reads `none` once its entity is gone. Each mod is built from strings
//! against Manifold's real host bundle and run on a scripted host; fails without an
//! engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const BOARD: &str = "component Board {
    var scores: [Player: int] = [:]
    var seen = 0

    on use(other) {
        seen = scores.count
        for p, s in scores {
            seen += s * 10
        }
    }
}
";

/// A player key is kept as the player's id: read with no player of that id in the
/// world (offline), its entry stays, and is written back as it was.
#[test]
fn a_player_key_persists_while_the_player_is_offline() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("board.pta", BOARD)]));
    let mut h = Scripted::new();
    h.server = true;
    // One row: the player { hi 5, lo 9 } with 7; `seen` 0.
    let start = Bytes::default()
        .uint(1)
        .uint(5)
        .uint(9)
        .int(7)
        .int(0)
        .done();
    h.parts.insert((4, part("board")), start);
    let mut run = Run::new(&linked, h);
    run.dispatch("Board", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("board"))].clone();
    let want = Bytes::default()
        .uint(1)
        .uint(5)
        .uint(9)
        .int(7)
        .int(71)
        .done();
    assert_eq!(after, want, "the offline player's entry is kept and read");
}

const ORDER: &str = "component Log {
    var at: [string: int] = [:]
    var turns = 0

    on use(other) {
        turns += 1
        at[\"pear\"] = turns
        at[\"apple\"] = turns * 10
        at[\"fig\"] = turns * 100
        at[\"apple\"] = turns * 1000
        if turns == 2 { at.remove(\"pear\") }
    }
}
";

/// A map's entries go in the order they were put in, whatever the keys: two runs
/// of the same uses (a replay) write the same rows in the same order.
#[test]
fn a_replay_sees_the_maps_order() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("log.pta", ORDER)]));
    let decls = declared(&backend, &linked);
    let play = || {
        let mut h = Scripted::new();
        h.parts.insert((4, part("log")), default_of(&decls, "log"));
        let mut run = Run::new(&linked, h);
        run.dispatch("Log", "use", (4, 40), (5, 50)).unwrap();
        let first = run.host().parts[&(4, part("log"))].clone();
        run.dispatch("Log", "use", (4, 40), (5, 50)).unwrap();
        (first, run.host().parts[&(4, part("log"))].clone())
    };
    let (a1, a2) = play();
    let (b1, b2) = play();
    assert_eq!((&a1, &a2), (&b1, &b2), "the replay writes the same bytes");
    let want1 = Bytes::default()
        .uint(3)
        .text("pear")
        .int(1)
        .text("apple")
        .int(1000)
        .text("fig")
        .int(100)
        .int(1)
        .done();
    assert_eq!(
        a1, want1,
        "in the order put in, a key set again in its place"
    );
    let want2 = Bytes::default()
        .uint(2)
        .text("apple")
        .int(2000)
        .text("fig")
        .int(200)
        .int(2)
        .done();
    assert_eq!(a2, want2, "the rest keep their order when one is taken out");
}

/// The map functions (finding a key, its index, the room rows take) are in a module
/// only when a mod has a map: a mod with none carries none of them.
#[test]
fn only_a_mod_with_maps_carries_the_map_functions() {
    let Some(backend) = backend() else { return };
    let names = |src: &str| -> Vec<String> {
        let linked = linked(build(&backend, &[("m.pta", src)]));
        linked
            .pir
            .functions
            .iter()
            .map(|f| f.name.clone())
            .filter(|n| n.starts_with("patina.map."))
            .collect()
    };
    let with = names(ORDER);
    assert!(!with.is_empty(), "a mod with a map carries them");
    let without = names(
        "component Log {
    var at = [1, 2, 3]
    var turns = 0

    on use(other) {
        turns += at.count
        at.add(turns)
    }
}
",
    );
    assert_eq!(
        without,
        Vec::<String>::new(),
        "a mod with none carries none"
    );
}

const HOT: &str = "trait Hot {
    fn heat() -> int
}

component Stove: Hot {
    fn heat() -> int {
        return 3
    }
}
";

const KEEPER: &str = "struct Pair {
    t: Hot?
    n: int
}

component Keeper {
    var last: Pair? = none
    var seen = 0

    on use(by) {
        if let p = last {
            if let t = p.t {
                seen = 2
            } else {
                seen = 1
            }
        }
    }
}
";

/// A struct's thing field kept in a `var` is `Hot?`: read once its entity is gone,
/// it is `none`; while the entity is there, it is the thing.
#[test]
fn a_structs_thing_field_kept_in_a_var_reads_none_once_gone() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hot.pta", HOT), ("keeper.pta", KEEPER)]));
    for (there, want) in [(true, 2i64), (false, 1)] {
        let mut h = Scripted::new();
        h.server = true;
        // `last`: some Pair, its `t` some thing (an entity's, case 0; offer 77; a
        // stale handle 11; lasting id 1001), `n` 2. Then `seen` 0.
        let start = Bytes::default()
            .uint(1)
            .uint(1)
            .uint(0)
            .uint(77)
            .uint(11)
            .uint(1001)
            .int(2)
            .int(0)
            .done();
        h.parts.insert((4, part("keeper")), start);
        h.on("manifold:entity/entity#resolve-id", move |cx, args| {
            let found = (there && args[0].i64() == 1001).then_some(111u64);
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
        run.dispatch("Keeper", "use", (4, 40), (5, 50)).unwrap();
        let after = run.host().parts[&(4, part("keeper"))].clone();
        let seen = after.last().copied();
        assert_eq!(
            seen,
            Some((want * 2) as u8),
            "the entity there: {there}; the part {after:?}"
        );
    }
}

/// A map is stored as the engine's list of `{ key, value }` records, and the shape
/// ledger names the var a map: its shape is `[int:int]`, its kinds the records.
#[test]
fn the_shape_ledger_names_a_map_var_a_map() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "ledger.pta",
            "component Ledger {\n    var marks: [int: int] = [:]\n    on use(other) { marks[1] = 2 }\n}\n",
        )],
    );
    let text = b.ledger.text();
    let row = text
        .lines()
        .find(|l| l.starts_with("ledger "))
        .unwrap_or_else(|| panic!("no row for the part: {text}"));
    assert!(row.contains("marks:[int:int]"), "{row}");
    assert!(row.contains("List(Record(key:I64|value:I64))"), "{row}");
}

/// Map parts are read with a faster reader (`varint_read_rows`), and only a mod with
/// a map carries it.
#[test]
fn only_a_mod_with_maps_carries_the_faster_map_part_reader() {
    let Some(backend) = backend() else { return };
    let carries = |src: &str| -> bool {
        let linked = linked(build(&backend, &[("m.pta", src)]));
        linked
            .pir
            .function(patina_manifold::codec::VARINT_READ_ROWS)
            .is_some()
    };
    assert!(carries(ORDER), "a mod with a map carries it");
    assert!(
        !carries("component Log {\n    var at = [1, 2, 3]\n    on use(other) { at.add(4) }\n}\n"),
        "a mod with none doesn't"
    );
}
