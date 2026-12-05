//! `Part.turn(axis, to:, over:)` (D16): the first argument bare, the rest labelled, and
//! `ease` left out turns the part evenly, the prelude's default `.linear` (the owner's
//! decision, 2026-12-04). The op is read back through the engine's own `EntityOp`
//! schema, so its ease is what the engine reads. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const POST: (u64, u64) = (4, 40);
const USER: (u64, u64) = (5, 50);

const DOOR: &str = "component Door {
    let pivot = entity.model.part(\"door\")

    on use(other) {
        pivot.turn(Axis.yaw, to: 90deg, over: 1s)
        pivot.turn(Axis.yaw, to: 0deg, over: 1s, ease: .out_bounce)
    }
}
";

fn host(ops: &Rc<RefCell<Vec<Vec<u8>>>>) -> Scripted {
    let mut h = Scripted::new();
    h.parts.insert((POST.0, part("door")), vec![]);
    h.on("manifold:entity/entity#check-ops", ok);
    let seen = Rc::clone(ops);
    h.on("manifold:entity/entity#submit", move |cx, args| {
        let n = args.len();
        let bytes = cx.bytes(args[n - 3], args[n - 2]);
        // `[u32 length][op]`.
        seen.borrow_mut().push(bytes[4..].to_vec());
        ok(cx, args)
    });
    h.on("manifold:world/world-time#tick-rate", |_, _| {
        Ok(vec![Val::I32(20)])
    });
    h
}

fn ease(backend: &patina_manifold::Backend, op: &[u8]) -> String {
    let v = patina_host::value::decode(
        &backend.bundle.schemas,
        &patina_host::schema::Ty::Ref("EntityOp".into()),
        op,
    )
    .expect("the op decodes as the engine's EntityOp");
    let Value::Variant(name, Some(turn)) = &v else {
        panic!("a variant with a payload wanted: {v:?}")
    };
    assert_eq!(name, "TurnPart");
    match at(turn, "ease") {
        Value::Variant(case, _) => case.clone(),
        other => panic!("an ease case wanted: {other:?}"),
    }
}

#[test]
fn a_turn_without_its_ease_turns_evenly() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("door.pta", DOOR)]));
    let ops: Rc<RefCell<Vec<Vec<u8>>>> = Default::default();
    let mut run = Run::new(&linked, host(&ops));
    run.dispatch("Door", "use", POST, USER).unwrap();
    let ops = ops.borrow();
    assert_eq!(ops.len(), 2, "two turns");
    assert_eq!(ease(&backend, &ops[0]), "Linear");
    assert_eq!(ease(&backend, &ops[1]), "OutBounce");
}
