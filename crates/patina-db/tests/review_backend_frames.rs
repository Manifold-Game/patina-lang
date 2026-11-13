//! Calls on other entities and the frames a run holds (review finding BK9 = IR-F3):
//! a frame is a copy of an entity's parts, and a call chain that comes back to an
//! entity the run already holds must see its changes and lose none. Run against a
//! scripted host. Skipped when no engine is linked.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const A: (u64, u64) = (11, 110);
const B: (u64, u64) = (22, 220);

fn duel(score: i64, hits: i64) -> Vec<u8> {
    Bytes::default().int(score).int(hits).done()
}

fn two_duellists() -> Scripted {
    let mut h = Scripted::new();
    for e in [A.0, B.0] {
        h.parts.insert((e, part("duel")), vec![]);
        h.parts.insert((e, part("duel--public")), duel(0, 0));
    }
    h
}

/// BK9: A's handler changes `score`, calls B, and B calls back into A. The call
/// back read A's part from the host (stale: A's change was only in its frame), and
/// when the handler ended its frame overwrote what the call back wrote.
#[test]
fn bk9_a_call_chain_that_comes_back_loses_nothing() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "duel.pta",
            "component Duel {
    sync var score = 0
    sync var hits = 0

    pub fn reward() {
        score += 1
    }

    pub fn strike(by: Entity with Duel) {
        hits += 1
        by.Duel.reward()
    }

    on touch(other: Entity with Duel) {
        score += 10
        other.Duel.strike(entity)
        // What the call back added is there to read.
        if score == 11 { score += 100 }
    }
}
",
        )],
    ));
    let mut run = Run::new(&linked, two_duellists());
    run.dispatch("Duel", "touch", A, B).unwrap();
    assert_eq!(
        run.host().parts[&(A.0, part("duel--public"))],
        duel(111, 0),
        "A: its own +10, the call back's +1, and it read both"
    );
    assert_eq!(run.host().parts[&(B.0, part("duel--public"))], duel(0, 1));
}

/// The same through a call on the run's own entity, reached as an `Entity` value.
#[test]
fn bk9_a_call_on_the_runs_own_entity_through_a_value_shares_its_state() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "duel.pta",
            "component Duel {
    sync var score = 0
    sync var hits = 0

    pub fn reward() {
        score *= 2
    }

    fn again(who: Entity with Duel) {
        who.Duel.reward()
    }

    on touch(other: Entity with Duel) {
        score += 10
        again(entity)
        score += 1
    }
}
",
        )],
    ));
    let mut run = Run::new(&linked, two_duellists());
    run.dispatch("Duel", "touch", A, B).unwrap();
    assert_eq!(
        run.host().parts[&(A.0, part("duel--public"))],
        duel(21, 0),
        "(0 + 10) doubled, then + 1"
    );
}

/// A call on another entity that fails after it came back to the caller's entity
/// leaves both as they were before the call: the engine's journal undoes it, and
/// the caller's frame agrees with the journal afterwards.
#[test]
fn bk9_a_failed_call_that_came_back_leaves_no_trace() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "duel.pta",
            "enum Oops { no }

component Duel {
    sync var score = 0
    sync var hits = 0

    pub fn reward() {
        score += 1
    }

    pub fn strike(by: Entity with Duel) -> int fails Oops {
        hits += 1
        by.Duel.reward()
        fail .no
    }

    on touch(other: Entity with Duel) {
        score += 10
        let got = match other.Duel.strike(entity) {
            v: int => v
            .no => 100
        }
        score += got
    }
}
",
        )],
    ));
    let mut run = Run::new(&linked, two_duellists());
    run.dispatch("Duel", "touch", A, B).unwrap();
    assert_eq!(
        run.host().parts[&(A.0, part("duel--public"))],
        duel(110, 0),
        "the call back's +1 is undone with the call"
    );
    assert_eq!(run.host().parts[&(B.0, part("duel--public"))], duel(0, 0));
}
