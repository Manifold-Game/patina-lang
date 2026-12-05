//! Waits the independent audit (2026-12-05) found refused: `??` after a wait applies
//! to what the wait gives, in every form (finding 3), and a `wait first` arm written
//! as a block gives its last expression, as a `match` arm does (finding 10). Without
//! an engine each test passes without building.

mod review_sema_support;
use review_sema_support::build;

#[test]
fn or_else_after_an_event_wait_handles_what_it_gives() {
    let Some(o) = build(&[(
        "scripts/watch.pta",
        "component Door {
    event moved(by: int)
}

component Watcher {
    needs door: Door
    var seen = 0
    var cooldown: time? = none

    fn watch(foe: Entity with Door) {
        let m = wait foe.Door.moved ?? return
        seen += m
        let n = wait foe.Door.moved, at_most: 5s ?? return
        seen += n
        let k = wait door.moved, at_most: 5s ?? 0
        seen += k
        wait (cooldown ?? 1s)
    }
}
",
    )]) else {
        return;
    };
    o.clean();
    let watch = o.pir("Watcher.watch");
    assert_eq!(
        watch.matches("call patina.task.take_event").count(),
        3,
        "each event wait is a site: {watch}"
    );
}

#[test]
fn a_wait_first_block_arm_gives_its_last_expression() {
    let Some(o) = build(&[(
        "scripts/duel.pta",
        "component Duel {
    var winner = 0

    fn run() -> int {
        wait 3s
        return 7
    }

    on use(by: Player) {
        winner = wait first {
            5s => 1
            10s => {
                let two = 2
                two
            }
        }
        winner = wait first {
            run() => 1
            10s => { 2 }
        }
    }
}
",
    )]) else {
        return;
    };
    o.clean();
}

/// A wait between operands is still refused where it stands (P0811): only the wait
/// itself, at a statement's top, has `??` after it.
#[test]
fn a_wait_in_the_way_out_of_a_qq_is_still_refused() {
    let Some(o) = build(&[(
        "scripts/watch.pta",
        "component Door {
    event moved(by: int)
}

component Watcher {
    var seen = 0

    fn slow() -> int {
        wait 1s
        return 1
    }

    fn watch(foe: Entity with Door) {
        let m = wait foe.Door.moved ?? slow()
        seen += m
    }
}
",
    )]) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0811", 14, "slow()"));
}
