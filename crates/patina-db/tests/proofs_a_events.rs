//! Decided rules of "Events and functions" (docs/decisions.md), built through every
//! stage against Manifold's real host bundle and run on a scripted host. Fails without
//! an engine.
//!
//! - `emit` raises the event to the engine and runs no handler inside the call: the
//!   emitting run reads its vars as they were, and the handler runs later, as a run of
//!   its own.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const BELL: &str = "component Bell {
    event rang()
    var heard = 0
    var seen = -1

    on use(other) {
        emit rang()
        seen = heard
    }

    on rang() {
        heard += 1
    }
}
";

/// `emit` never runs a handler inside the call: the run that emits hands the event to
/// the engine (`messages.raise`) and goes on, its own handler not yet run, so the line
/// after the `emit` reads `heard` as it was [D4; A2].
#[test]
fn emit_raises_the_event_and_runs_no_handler_inside_the_call() {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("bell.pta", BELL)]));
    let decls = declared(&backend, &l);
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &decls, 4, false);
    let raised = Rc::new(RefCell::new(0));
    let r = Rc::clone(&raised);
    h.on("manifold:entity/messages#raise", move |cx, args| {
        *r.borrow_mut() += 1;
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&l, h);
    run.dispatch("Bell", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(*raised.borrow(), 1, "the event goes to the engine");
    assert_eq!(
        run.host().parts[&(4, part("bell"))],
        Bytes::default().int(0).int(0).done(),
        "no handler ran inside the emit: heard 0, and seen read it as 0"
    );
}
