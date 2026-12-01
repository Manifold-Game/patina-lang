//! Rung 10's backend: a map is declared as the engine's list of `{ key, value }`
//! rows, a player and a moment in it carry their roles at their paths, and a map's
//! part travels through the linked module and back as those rows, in the order the
//! entries were added [A5, Q2]. Run against a scripted host. Fails without an
//! engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// A field kind as text: `List({key: I64, value: I64})`.
fn kind(v: &Value) -> String {
    match v {
        Value::Variant(n, None) => n.clone(),
        Value::Variant(n, Some(inner)) if n == "Record" => {
            let fields: Vec<String> = items(inner)
                .iter()
                .map(|f| format!("{}: {}", text(at(f, "name")), kind(at(f, "kind"))))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Variant(n, Some(inner)) => format!("{n}({})", kind(inner)),
        other => format!("{other:?}"),
    }
}

const BOOK: &str = "struct Entry {
    who: Player
    score: int
    at: Moment
}

component Book {
    var entries: [int: Entry] = [:]
    var seen = 0

    on use(other) {
        seen = entries.count
    }
}
";

#[test]
fn a_map_is_declared_as_rows_with_roles_at_their_paths() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("book.pta", BOOK)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "book");
    let entries = &schema.iter().find(|(n, _)| n == "entries").unwrap().1;
    assert_eq!(
        kind(entries),
        "List({key: I64, value: {who: {hi: U64, lo: U64}, score: I64, at: I64}})"
    );
    let mut roles = Vec::new();
    for r in items(at(&decls, "script.field_roles")) {
        let role = match at(r, "role") {
            Value::Variant(n, _) => n.clone(),
            other => format!("{other:?}"),
        };
        roles.push((text(at(r, "field")).to_string(), role));
    }
    assert!(
        roles.contains(&("entries.value.who".into(), "Player".into())),
        "{roles:?}"
    );
    assert!(
        roles.contains(&("entries.value.at".into(), "Moment".into())),
        "{roles:?}"
    );
    // An empty map is declared as an empty list, and `seen` as 0.
    assert_eq!(default_of(&decls, "book"), [0, 0]);
}

const TALLY: &str = "component Tally {
    var scores: [int: int] = [:]
    var seen = 0

    on use(other) {
        let n = (scores[1] ?? 0) + 1
        scores[1] = n
        scores[2] = n * 10
        seen = scores.count * 100 + (scores[1] ?? 0)
    }
}
";

#[test]
fn a_maps_part_travels_as_its_rows() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tally.pta", TALLY)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("tally")), default_of(&decls, "tally"));
    let mut run = Run::new(&linked, h);
    run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    // Two rows, `{1: 1}` then `{2: 10}`, and `seen`.
    let first = Bytes::default()
        .uint(2)
        .int(1)
        .int(1)
        .int(2)
        .int(10)
        .int(201)
        .done();
    assert_eq!(run.host().parts[&(4, part("tally"))], first);
    // Read back, changed in place, written in the same order.
    run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    let second = Bytes::default()
        .uint(2)
        .int(1)
        .int(2)
        .int(2)
        .int(20)
        .int(202)
        .done();
    assert_eq!(run.host().parts[&(4, part("tally"))], second);
}

const SHELF: &str = "component Shelf {
    var rows: [int: int] = [:]
    var step = 0

    on use(other) {
        step += 1
        if step == 1 {
            rows[1] = 10
            rows[2] = 20
            rows[3] = 30
            rows[4] = 40
        }
        if step == 2 {
            rows[5] = 50
        }
        if step == 3 {
            rows[3] = 33
        }
        if step == 4 {
            rows.remove(2)
        }
        if step == 5 {
            let x = rows[4] ?? 0
            rows[6] = x
        }
    }
}
";

/// A map written back copies the bytes of the rows before the first one the run
/// changed and encodes the rest ([`patina_ir::maps`]): each run here reads the part
/// the one before wrote, and changes it at the end, in the middle, or not at all
/// before adding.
#[test]
fn a_map_written_back_keeps_the_rows_a_run_did_not_change() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("shelf.pta", SHELF)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("shelf")), default_of(&decls, "shelf"));
    let mut run = Run::new(&linked, h);
    let rows = |pairs: &[(i64, i64)], step: i64| {
        let mut b = Bytes::default().uint(pairs.len() as u64);
        for &(k, v) in pairs {
            b = b.int(k).int(v);
        }
        b.int(step).done()
    };
    let expect = [
        rows(&[(1, 10), (2, 20), (3, 30), (4, 40)], 1),
        // Added after the others: the four decoded rows are copied.
        rows(&[(1, 10), (2, 20), (3, 30), (4, 40), (5, 50)], 2),
        // Put in place of the third: the two before it are copied.
        rows(&[(1, 10), (2, 20), (3, 33), (4, 40), (5, 50)], 3),
        // The second taken out: the first is copied, the rest move down.
        rows(&[(1, 10), (3, 33), (4, 40), (5, 50)], 4),
        // Read, then one added.
        rows(&[(1, 10), (3, 33), (4, 40), (5, 50), (6, 40)], 5),
    ];
    for (i, want) in expect.iter().enumerate() {
        run.dispatch("Shelf", "use", (4, 40), (5, 50)).unwrap();
        assert_eq!(
            &run.host().parts[&(4, part("shelf"))],
            want,
            "after run {}",
            i + 1
        );
    }
}

const STALL: &str = "enum Side { bid, ask }

component Stall {
    var total = 0
    var last = Side.bid
    var said = 0

    on request add(player: Player, n: int, side: Side, firm: bool) {
        total += n
        last = side
        if firm { said += 1 }
    }
}
";

/// Where the test puts a request's value bytes for the guest.
const VALUES: u32 = 3 << 20;

/// `patina.request.Stall.add` on entity 4, from the player with id (1, 2), the
/// values `bytes` sent by a screen or not.
fn add(run: &mut Run<'_>, bytes: &[u8], screen: bool) {
    run.m.mem.ensure(VALUES + bytes.len() as u32 + 8);
    run.m.mem.write(VALUES, bytes).unwrap();
    run.call(
        "patina.request.Stall.add",
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(9),
            Val::I64(1),
            Val::I64(2),
            Val::I32(VALUES as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(i32::from(screen)),
        ],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

use patina_interp::Val;

#[test]
fn a_request_is_declared_and_its_values_decoded_in_either_form() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("stall.pta", STALL)]));
    let decls = declared(&backend, &linked);
    let reqs = items(at(&decls, "script.requests"));
    assert_eq!(reqs.len(), 1);
    assert_eq!(text(at(&reqs[0], "component")), "stall");
    assert_eq!(text(at(&reqs[0], "name")), "add");
    // As a screen sends them, the larger form: the list's length (5), and a tag
    // and a value each (6, 6, 2); client code's are 10, 5 and 1.
    assert_eq!(uint(at(&reqs[0], "max_bytes")), 19);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("stall")), default_of(&decls, "stall"));
    // Nobody is connected: the sender has no body, and needs none.
    players_mocks(&mut h, &backend, Vec::new);
    // A dropped request is said in the mod's log [items-screens-1].
    let said: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let into = std::rc::Rc::clone(&said);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        into.borrow_mut().push(cx.text(args[1], args[2]));
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    // Client code: postcard in order, 5, `.ask`, true.
    add(
        &mut run,
        &Bytes::default().int(5).uint(1).byte(1).done(),
        false,
    );
    let state = |run: &mut Run<'_>| run.host().parts[&(4, part("stall"))].clone();
    assert_eq!(
        state(&mut run),
        Bytes::default().int(5).uint(1).int(1).done()
    );
    // A screen: three `BindingValue`s, a `U32` 7, a `U16` 0 (`.bid`) and a `Bool`.
    let screen = Bytes::default()
        .uint(3)
        .uint(1)
        .uint(7)
        .uint(0)
        .uint(0)
        .uint(3)
        .byte(0)
        .done();
    add(&mut run, &screen, true);
    assert_eq!(
        state(&mut run),
        Bytes::default().int(12).uint(0).int(1).done()
    );
    // Dropped, each: too few values, a byte left over, a case the enum has not,
    // a bool that is not one, a screen's float that is no whole number where an int
    // is wanted (1.5: a whole one is the int it is).
    for (bytes, screen) in [
        (Bytes::default().int(5).done(), false),
        (
            Bytes::default().int(5).uint(1).byte(1).byte(0).done(),
            false,
        ),
        (Bytes::default().int(5).uint(7).byte(1).done(), false),
        (Bytes::default().int(5).uint(1).byte(2).done(), false),
        (
            Bytes::default()
                .uint(3)
                .uint(2)
                .byte(0)
                .byte(0)
                .byte(0xc0)
                .byte(0x3f)
                .uint(0)
                .uint(0)
                .uint(3)
                .byte(1)
                .done(),
            true,
        ),
    ] {
        add(&mut run, &bytes, screen);
        assert_eq!(
            state(&mut run),
            Bytes::default().int(12).uint(0).int(1).done(),
            "dropped: {bytes:?}"
        );
    }
    // Each said once, in words, and the two that ran said nothing.
    assert_eq!(
        *said.borrow(),
        vec![patina_manifold::requests::DROPPED_WORDS.to_string(); 5]
    );
}
