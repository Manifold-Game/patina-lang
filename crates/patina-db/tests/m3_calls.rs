//! `docs/patina-1.0.md` 166 and 167: what the compiler makes, against Manifold's real
//! host bundle. The runs themselves are the e2e's (`e2e/manifold/tests/m3_waiting_calls.rs`).
//!
//! - 166 (M3): a call on another entity's function of the mod's own that waits makes
//!   the caller wait: no P0804; the caller starts the callee's task through `~begin` on
//!   that entity and waits on its key.
//! - 167: a call that gives nothing, on an entity a parameter or a var holds, is held
//!   when that entity is still to come, whatever function the call is written in.

mod review_sema_support;
use review_sema_support::probe;

/// 166: the caller's code starts the bell's task on the bell's entity (`toll~begin`,
/// through its remote entry) and waits on it; the task's two functions are made for
/// it, though `Bell` is not a `pub` component.
#[test]
fn a_waiting_call_on_another_entity_starts_its_task_there_and_waits_on_it() {
    let Some(o) = probe(
        "component Bell {
    sync var tolls = 0
    pub fn toll(times: int) -> int {
        wait 1s
        tolls += times
        return tolls
    }
}
component Lever {
    var heard = 0
    on use(by: Player) {
        pull(by)
    }
    fn pull(bell: Entity with Bell) {
        heard = bell.Bell.toll(2)
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let pull = o.pir("Lever.pull");
    assert!(
        pull.contains("patina.remote.Bell.toll~begin"),
        "the caller starts the task on the bell's entity:\n{pull}"
    );
    // The task's own function, and the beginning that starts it.
    o.pir("Bell.toll~waits");
    o.pir("Bell.toll~begin");
}

/// 166: an `internal fn` of the mod's own is waited on as a `pub fn` is.
#[test]
fn a_waiting_internal_function_on_another_entity_is_waited_on_too() {
    let Some(o) = probe(
        "component Bell {
    sync var tolls = 0
    internal fn toll() {
        wait 1s
        tolls += 1
    }
}
component Lever {
    on use(by: Player) {
        pull(by)
    }
    fn pull(bell: Entity with Bell) {
        bell.Bell.toll()
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert!(
        o.pir("Lever.pull")
            .contains("patina.remote.Bell.toll~begin")
    );
}

/// 167: `arm` is handed an entity by a parameter; its `e.Target.mark(7)` gives
/// nothing, so it is held when the entity is still to come (a held function is made
/// for it and started then), though `arm` did not spawn the entity. One that answers
/// is not held.
#[test]
fn a_call_on_an_entity_a_parameter_holds_is_held_when_it_is_still_to_come() {
    let Some(o) = probe(
        "component Target {
    var marks = 0
    pub fn mark(n: int) { marks += n }
    pub fn count() -> int { return marks }
}
component Spawner {
    let target: Prefab with Target = @game:goblin
    var made: Entity? = none
    var asked = 0
    on use(by: Player) {
        let e = world.spawn(target, at: by.position)
        arm(e)
    }
    fn arm(e: Entity with Target) {
        e.Target.mark(7)
        asked = e.Target.count()
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let arm = o.pir("Spawner.arm");
    // Held: a test of whether the entity is still to come, and the held function
    // started as a task then; the call as written otherwise.
    assert_eq!(
        arm.matches("call patina.task.spawn(").count(),
        1,
        "the call is held when the entity is still to come:\n{arm}"
    );
    assert_eq!(
        arm.matches("call patina.remote.Target.count(").count(),
        1,
        "a call that answers is not held:\n{arm}"
    );
    assert!(
        arm.find("call patina.task.spawn(") < arm.find("call patina.remote.Target.mark("),
        "the held start comes first, in the entity's test:\n{arm}"
    );
}

/// 167 with a host function's last parameter that defaults to `none` (tier 1's
/// `follow(path, speed:)`): held calls that never give it hold no speed, so the held
/// function and the follow it makes are as they were before speeds; one that gives
/// it holds the speed and hands it on, and a call on an entity that is there is made
/// with the speed or without it as written.
#[test]
fn a_held_follow_holds_a_speed_only_when_one_is_given() {
    let src = |speed: &str| {
        format!(
            "component Lane {{
    let road: Path
    let goblin: Prefab = @game:goblin
    on use(by: Player) {{
        let e = world.spawn(goblin, at: by.position)
        e.PathFollower.follow(road)
        let f = world.spawn(goblin, at: by.position)
        f.PathFollower.follow(road{speed})
    }}
}}
"
        )
    };
    let Some(o) = probe(&src("")) else { return };
    o.clean();
    let held = o.pir("Lane.held#PathFollower.follow");
    assert!(
        held.contains("call patina.host.path.follow(") && !held.contains("F64"),
        "no speed is held:\n{held}"
    );
    let used = o.pir("Lane.use");
    assert!(
        !used.contains("path.follow.at"),
        "no speed is given:\n{used}"
    );

    let Some(o) = probe(&src(", speed: 2m/s")) else {
        return;
    };
    o.clean();
    let held = o.pir("Lane.held#PathFollower.follow");
    assert!(
        held.contains("call patina.host.path.follow.at("),
        "the speed is held and handed on:\n{held}"
    );
    let used = o.pir("Lane.use");
    assert!(
        used.contains("call patina.host.path.follow(")
            && used.contains("call patina.host.path.follow.at(")
            && used.contains("store.F64")
            && used.contains("2f64"),
        "each call as written, and the speed held:\n{used}"
    );
}
