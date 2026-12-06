//! Proofs of decided `defer` rules no test named yet (`docs/decisions.md`,
//! Creatures, H5): several `defer`s in one block run last first, and a failed
//! function's undo covers what its `defer`s did. Run in the interpreter's world,
//! whose host writes down a nested run's marks and each event raised.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::{PLAYER, World};

/// Several `defer`s in one block run when it ends, the last reached first [H5].
#[test]
fn several_defers_in_one_block_run_last_first() {
    let c = compile(
        "component Drill {
    sync var order = 0

    fn work() {
        defer { order = order * 10 + 1 }
        defer { order = order * 10 + 2 }
        defer { order = order * 10 + 3 }
        order = 9
    }

    on use(player: Player) {
        work()
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    assert_eq!(w.int("Drill", "order"), 9321, "3, then 2, then 1");
}

/// A function that fails is undone with what its `defer`s did: the defer runs inside
/// the nested run the failure ends, so the host undoes it with the rest [H5, A2].
#[test]
fn a_failed_functions_undo_covers_its_defers() {
    let c = compile(
        "enum Oops { bad }

component Drill {
    event cleaned()
    var seen = 0

    fn risky() fails Oops {
        defer { emit cleaned() }
        seen += 1
        fail .bad
    }

    on use(player: Player) {
        risky() ?? return
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    let log: Vec<(String, Vec<Val>)> =
        w.m.host
            .log
            .iter()
            .filter(|e| e.name.starts_with("emit:") || e.name.starts_with("run_"))
            .map(|e| (e.name.clone(), e.args.clone()))
            .collect();
    let names: Vec<&str> = log.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["run_begin", "emit:Drill.cleaned", "run_end"],
        "the defer's event inside the failed call's run"
    );
    assert_eq!(log[2].1, [Val::I32(0)], "the run ends failed: {log:?}");
}

/// A failure passed up with `try` leaves the function the same way: its `defer`s run
/// on the way out, inside the run the failure undoes [H5, A1].
#[test]
fn a_failure_passed_up_runs_the_defers_it_leaves() {
    let c = compile(
        "enum Oops { bad }

component Drill {
    event cleaned()
    event passed()

    fn risky() fails Oops {
        fail .bad
    }

    fn outer() fails Oops {
        defer { emit cleaned() }
        try risky()
        emit passed()
    }

    on use(player: Player) {
        outer() ?? return
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    let names: Vec<String> =
        w.m.host
            .log
            .iter()
            .filter(|e| e.name.starts_with("emit:"))
            .map(|e| e.name.clone())
            .collect();
    assert_eq!(
        names,
        ["emit:Drill.cleaned"],
        "the defer ran; the rest didn't"
    );
}
