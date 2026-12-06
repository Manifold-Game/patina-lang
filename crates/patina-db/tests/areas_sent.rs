//! An `Area` and a `BlockPos` sent: an event's values and another mod's call carry
//! them as they carry a place, as bytes the host never reads (`wire`). A block's place
//! is its three whole numbers, each a zigzag varint; an area its case, a varint, then
//! that case's values. Against Manifold's real host bundle, run in the interpreter
//! against a scripted host. Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::{Backend, Linked};
use review_backend_support::*;

/// The provider's mod id.
const DEP: &str = "plots";

fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// Build the provider from `text` and give it and its surface.
fn provider(backend: &Arc<Backend>, text: &str) -> (Build, patina_sema::Interface) {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/plots.pta", text.to_string());
    let b = db.build(DEP, &Default::default());
    assert!(
        errors(&b).is_empty(),
        "the provider builds: {:#?}",
        errors(&b)
    );
    (b, db.interface(DEP))
}

/// Build the dependent from `text` against `surfaces`.
fn dependent(backend: &Arc<Backend>, text: &str, surfaces: Vec<patina_sema::Interface>) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.build(MOD, &Default::default())
}

const PLOT: &str = "pub component Plot {
    var x = 0
    var inside = 0

    pub fn mark(zone: Area, corner: BlockPos) {
        x = corner.x
        if zone.contains(corner) { inside = 1 }
    }

    pub fn home() -> Area {
        return Area.sphere(BlockPos(x: 1, y: -1, z: 0), radius: 2)
    }
}
";

const SURVEYOR: &str = "component Surveyor {
    var got = 0

    on use(by: Entity) {
        if let p: Entity with Plot = by {
            p.Plot.mark(Area.box(BlockPos(x: 1, y: 2, z: 3), to: BlockPos(x: 4, y: 5, z: 6)), corner: BlockPos(x: -2, y: 64, z: 7))
            let home = p.Plot.home()
            if home.contains(BlockPos(x: 1, y: 0, z: 0)) { got = 1 }
        }
    }
}
";

/// zigzag varints of whole numbers.
fn ints(ns: &[i64]) -> Vec<u8> {
    ns.iter().fold(Bytes::default(), |b, n| b.int(*n)).done()
}

/// The caller's side: each call between mods `Surveyor` makes, as the function's id
/// and the bytes it sends; each answered with `answer`'s bytes for its function.
fn calls_made(
    backend: &Arc<Backend>,
    caller: &Linked,
    answer: impl Fn(u64) -> Vec<u8> + 'static,
) -> (Vec<(u64, Vec<u8>)>, Vec<u8>) {
    use patina_wasm::abi::Types;
    let decls = declared(backend, caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("surveyor")), default_of(&decls, "surveyor"));
    h.parts.insert(
        (4, patina_manifold::xcalls::component_type(DEP, "Plot")),
        Vec::new(),
    );
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        let function = args[3].i64() as u64;
        c.borrow_mut().push((function, cx.bytes(args[4], args[5])));
        let reply = answer(function);
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&reply);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, reply.len() as u32);
        Ok(vec![])
    });
    let mut run = Run::new(caller, h);
    run.dispatch("Surveyor", "use", (2, 20), (4, 40)).unwrap();
    let part = run.host().parts[&(2, part("surveyor"))].clone();
    let calls = called.borrow().clone();
    (calls, part)
}

/// The callee's side: `function` of `Plot` offered to another mod's call, run on
/// `bytes` on entity 4; its part after, and the bytes it answers with.
fn offered(
    backend: &Arc<Backend>,
    callee: &Linked,
    function: &str,
    bytes: &[u8],
) -> (Vec<u8>, Vec<u8>) {
    let decls = declared(backend, callee);
    let type_id = patina_manifold::decls::type_id(&format!("{DEP}:plot"));
    let mut h = Scripted::new();
    h.parts.insert((4, type_id), default_of(&decls, "plot"));
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 4);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    let mut run = Run::new(callee, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, bytes).unwrap();
    let out = run
        .call(
            &format!("patina.offer.Plot.{function}"),
            &[
                Val::I32(1),
                Val::I64(4),
                Val::I32(AT as i32),
                Val::I32(bytes.len() as i32),
            ],
        )
        .unwrap();
    let reply = run
        .m
        .mem
        .read(out[0].i32() as u32, (out[1].i32() & i32::MAX) as u32)
        .unwrap()
        .to_vec();
    let part = run.host().parts[&(4, type_id)].clone();
    (part, reply)
}

/// What another mod's call takes and gives may be an `Area` or a `BlockPos`.
#[test]
fn an_area_and_a_place_cross_to_another_mod() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, PLOT);
    let b = dependent(&backend, SURVEYOR, vec![s]);
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
}

/// The caller writes an area's case and its corners, and a place's three numbers;
/// it reads an area given back.
#[test]
fn the_caller_sends_an_area_and_a_place_as_their_numbers() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, PLOT);
    let caller = linked(dependent(&backend, SURVEYOR, vec![s]));
    let id = |f: &str| patina_manifold::xcalls::function_id(&format!("{DEP}::Plot.{f}"));
    let home = id("home");
    let (calls, part) = calls_made(&backend, &caller, move |f| {
        if f == home {
            // `sphere(centre: (1, -1, 0), radius: 2)`: its case 1.
            [&[1][..], &ints(&[1, -1, 0, 2])].concat()
        } else {
            Vec::new()
        }
    });
    assert_eq!(calls.len(), 2, "{calls:?}");
    // `box((1, 2, 3), (4, 5, 6))` is case 0; then the corner (-2, 64, 7).
    assert_eq!(
        calls[0],
        (
            id("mark"),
            [&[0][..], &ints(&[1, 2, 3, 4, 5, 6]), &ints(&[-2, 64, 7])].concat()
        )
    );
    assert_eq!(calls[1], (home, Vec::new()));
    assert_eq!(part, ints(&[1]), "the sphere it read back holds (1, 0, 0)");
}

/// The callee reads them as the caller wrote them, and answers with its area.
#[test]
fn the_callee_reads_an_area_and_a_place() {
    let Some(backend) = backend() else { return };
    let (b, _) = provider(&backend, PLOT);
    let callee = linked(b);
    let inside = [&[0][..], &ints(&[0, 0, 0, 9, 9, 9]), &ints(&[3, 4, 5])].concat();
    let (part, _) = offered(&backend, &callee, "mark", &inside);
    assert_eq!(part, ints(&[3, 1]), "x 3, inside");
    let outside = [&[0][..], &ints(&[0, 0, 0, 9, 9, 9]), &ints(&[-3, 4, 5])].concat();
    let (part, _) = offered(&backend, &callee, "mark", &outside);
    assert_eq!(part, ints(&[-3, 0]), "x -3, outside");
    let (_, reply) = offered(&backend, &callee, "home", &[]);
    assert_eq!(reply, [&[1][..], &ints(&[1, -1, 0, 2])].concat());
}

const CLAIMS: &str = "component Claim {
    event claimed(zone: Area, corner: BlockPos)

    on use(by: Entity) {
        emit claimed(Area.column(BlockPos(x: 0, y: 60, z: -1), radius: 2, height: 5), corner: BlockPos(x: 7, y: 61, z: -8))
    }
}

component Ledger {
    needs claim: Claim
    var heard = 0

    on claim.claimed(zone: Area, corner: BlockPos) {
        if zone.contains(corner) { heard = 1 }
    }
}
";

/// An event carries an area and a place: the raise's values are their numbers.
#[test]
fn an_event_carries_an_area_and_a_place() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("claims.pta", CLAIMS)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &decls, 4, false);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&sent);
    h.on("manifold:entity/messages#raise", move |cx, args| {
        s.borrow_mut().push(cx.bytes(args[3], args[4]));
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Claim", "use", (4, 40), (5, 50)).unwrap();
    // `column(base: (0, 60, -1), radius: 2, height: 5)` is case 2.
    assert_eq!(
        *sent.borrow(),
        [[&[2][..], &ints(&[0, 60, -1, 2, 5]), &ints(&[7, 61, -8])].concat()]
    );
}
