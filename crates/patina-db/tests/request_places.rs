//! D1: a request carries a `Vec3`, a `BlockPos` and an `Entity`. Compiled against
//! Manifold's real host bundle and run on the scripted host. Client code sends a
//! place's numbers and an entity as the id this connection's server knows it by
//! (`client-ids.of`); the server finds the entity again in the sender's view
//! (`client-ids.resolve-id`), and lets the request go without a word when it isn't
//! there. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use patina_interp::{Trap, Val};
use review_backend_support::*;

/// The first four arguments of each `client-ids#resolve-id` call the test saw.
type Asked = Rc<RefCell<Vec<(i64, i64, i64, i32)>>>;

const AIMER: &str = "component Aimer {
    var height = 0m
    var row = 0
    var shots = 0

    on request aim(player: Player, at: Vec3, cell: BlockPos, target: Entity) {
        height = at.y
        row = cell.z
        shots += 1
    }
}

component Spot {
    sync var at: Vec3? = none
}

client component Pointer {
    needs spot: Spot

    on frame {
        if let p = spot.at {
            requests.send(Aimer.aim, at: p, cell: BlockPos(x: 4, y: 64, z: -2), target: entity)
        }
    }
}
";

/// Where the test puts a request's value bytes for the guest.
const VALUES: u32 = 3 << 20;

fn aim(run: &mut Run<'_>, bytes: &[u8]) -> Result<(), Trap> {
    run.m.mem.ensure(VALUES + bytes.len() as u32 + 8);
    run.m.mem.write(VALUES, bytes).unwrap();
    run.call(
        "patina.request.Aimer.aim",
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(9),
            Val::I64(1),
            Val::I64(2),
            Val::I32(VALUES as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(0),
        ],
    )?;
    run.call("patina.rt.post", &[Val::I32(0)]).map(|_| ())
}

/// Client code's bytes: the point's three floats, the cell's three zigzag ints,
/// the entity's id.
fn values(at: [f64; 3], cell: [i64; 3], id: u8) -> Vec<u8> {
    let mut b = Vec::new();
    for x in at {
        b.extend(x.to_le_bytes());
    }
    for c in cell {
        varint(((c << 1) ^ (c >> 63)) as u64, &mut b);
    }
    b.push(id);
    b
}

#[test]
fn a_request_carries_a_place_and_a_thing_found_again() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("aim.pta", AIMER)]));
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("aimer")), default_of(&decls, "aimer"));
    players_mocks(&mut h, &backend, Vec::new);
    // The sender's client knows entity 77 (lasting id 7700) by 41; nothing else.
    let asked: Asked = Rc::default();
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/client-ids#resolve-id", move |cx, args| {
        seen.borrow_mut()
            .push((args[0].i64(), args[1].i64(), args[2].i64(), args[3].i32()));
        let rp = args[4].i32() as u32;
        cx.u8(rp, 0);
        let found = args[3].i32() == 41;
        cx.u8(rp + 8, u8::from(found));
        cx.u64(rp + 16, if found { 77 } else { 0 });
        cx.u64(rp + 24, if found { 7700 } else { 0 });
        Ok(vec![])
    });
    let lines: Rc<RefCell<Vec<String>>> = Rc::default();
    let said = Rc::clone(&lines);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        said.borrow_mut()
            .push(String::from_utf8(cx.bytes(args[1], args[2])).unwrap());
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let state = |run: &mut Run<'_>| run.host().parts[&(4, part("aimer"))].clone();
    aim(&mut run, &values([1.0, 2.5, 3.0], [4, 64, -2], 41)).expect("runs");
    assert_eq!(
        state(&mut run),
        Bytes::default().float(2.5).int(-2).int(1).done()
    );
    assert_eq!(asked.borrow().as_slice(), [(9, 1, 2, 41)]);
    // An entity the sender's client no longer sees: let go without a word.
    aim(&mut run, &values([1.0, 9.0, 3.0], [4, 64, 5], 42)).expect("let go");
    assert!(lines.borrow().is_empty(), "{:?}", lines.borrow());
    // A point that is no number: dropped, and the log says so.
    aim(&mut run, &values([1.0, f64::NAN, 3.0], [4, 64, 5], 41)).expect("dropped");
    assert_eq!(
        lines.borrow().as_slice(),
        [patina_manifold::requests::DROPPED_WORDS]
    );
    assert_eq!(
        state(&mut run),
        Bytes::default().float(2.5).int(-2).int(1).done()
    );
}

#[test]
fn client_code_sends_a_place_and_its_entitys_id() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("aim.pta", AIMER)]));
    let mut h = Scripted::new();
    // This client's entity 5 is the server's 41; any other is client-only.
    h.on("manifold:entity/client-ids#of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        let known = args[0].i64() == 5;
        cx.u8(rp + 4, u8::from(known));
        cx.u32(rp + 8, if known { 41 } else { 0 });
        Ok(vec![])
    });
    let sent: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let seen = Rc::clone(&sent);
    h.on("manifold:net/requests#send", move |cx, args| {
        seen.borrow_mut().push(cx.bytes(args[5], args[6]));
        let rp = args[7].i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let send = |run: &mut Run<'_>, handle: i64| {
        run.call(
            "patina.client.request.Aimer.aim",
            &[
                Val::F64(0.0),
                Val::F64(1.0),
                Val::F64(0.0),
                Val::I64(4),
                Val::I64(64),
                Val::I64(-2),
                Val::I64(handle),
                Val::I64(0),
                Val::I64(handle),
                Val::I64(0),
            ],
        )
        .expect("sends");
    };
    send(&mut run, 5);
    assert_eq!(
        sent.borrow().as_slice(),
        [values([0.0, 1.0, 0.0], [4, 64, -2], 41)]
    );
    // A client-only entity: nothing is sent.
    send(&mut run, 6);
    assert_eq!(sent.borrow().len(), 1);
}

const GATED: &str = "component Door {
    var shut = 0
}

component Purse {
    var coins = 0
}

component Aimer {
    var height = 0m
    var row = 0
    var shots = 0

    on request aim(player: Player with Purse, at: Vec3, cell: BlockPos, target: Entity with Door) {
        height = at.y
        row = cell.z
        shots += 1
    }
}
";

/// A `with` on the entity a request carries is checked as the sender's is: the
/// thing found again in the sender's view must carry what it says, or the request is
/// let go without a word, the same as when the sender's body lacks what the player's
/// `with` says.
#[test]
fn a_with_on_the_entity_is_checked_as_the_senders_is() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("aim.pta", GATED)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("aimer")), default_of(&decls, "aimer"));
    // The sender's body (5) carries a purse; entity 77 a door, 78 none.
    h.parts
        .insert((5, part("purse")), default_of(&decls, "purse"));
    h.parts
        .insert((77, part("door")), default_of(&decls, "door"));
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some((5, 50)),
        }]
    });
    // The sender's client knows entity 77 by 41 and 78 by 43.
    h.on("manifold:entity/client-ids#resolve-id", move |cx, args| {
        let rp = args[4].i32() as u32;
        cx.u8(rp, 0);
        let (found, entity) = match args[3].i32() {
            41 => (true, 77u64),
            43 => (true, 78),
            _ => (false, 0),
        };
        cx.u8(rp + 8, u8::from(found));
        cx.u64(rp + 16, entity);
        cx.u64(rp + 24, entity * 100);
        Ok(vec![])
    });
    let lines: Rc<RefCell<Vec<String>>> = Rc::default();
    let said = Rc::clone(&lines);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        said.borrow_mut()
            .push(String::from_utf8(cx.bytes(args[1], args[2])).unwrap());
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let shots = |run: &mut Run<'_>| {
        let b = run.host().parts[&(4, part("aimer"))].clone();
        let mut at = 8;
        varint_at(&b, &mut at);
        zigzag(varint_at(&b, &mut at))
    };
    aim(&mut run, &values([1.0, 2.5, 3.0], [4, 64, -2], 41)).expect("runs");
    assert_eq!(
        shots(&mut run),
        1,
        "a door, and the sender's purse: handled"
    );
    aim(&mut run, &values([1.0, 2.5, 3.0], [4, 64, -2], 43)).expect("let go");
    assert_eq!(shots(&mut run), 1, "the thing has no door: let go");
    assert!(
        lines.borrow().is_empty(),
        "without a word: {:?}",
        lines.borrow()
    );
    // The sender's own `with`, the same way.
    run.host().parts.remove(&(5, part("purse")));
    aim(&mut run, &values([1.0, 2.5, 3.0], [4, 64, -2], 41)).expect("let go");
    assert_eq!(shots(&mut run), 1, "the sender has no purse: let go");
    assert!(
        lines.borrow().is_empty(),
        "without a word: {:?}",
        lines.borrow()
    );
    run.host()
        .parts
        .insert((5, part("purse")), default_of(&decls, "purse"));
    aim(&mut run, &values([1.0, 2.5, 3.0], [4, 64, -2], 41)).expect("runs");
    assert_eq!(shots(&mut run), 2, "both again: handled");
}

fn varint_at(b: &[u8], at: &mut usize) -> u64 {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let x = b[*at];
        *at += 1;
        v |= u64::from(x & 0x7f) << shift;
        if x & 0x80 == 0 {
            return v;
        }
        shift += 7;
    }
}

fn zigzag(u: u64) -> i64 {
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}
