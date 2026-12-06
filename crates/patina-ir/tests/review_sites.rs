//! Wait sites: their ids and layouts (review findings W4, W5, W6; calls C and D), a
//! frame that matches no site (W5), and a task cancelled before it runs (W9, call E).

mod support;

use crate::support::compile;
use patina_interp::Trap;
use patina_interp::world::{FrameRec, PLAYER, Resumed, Task, World};
use patina_ir::suspend;

/// A function's wait sites: name, id, layout.
fn sites(src: &str, function: &str) -> Vec<(String, u32, u64)> {
    let c = compile(src);
    c.body(function)
        .lowered
        .sites_wait
        .iter()
        .map(|s| (s.name.clone(), s.site, s.layout))
        .collect()
}

fn site(all: &[(String, u32, u64)], name: &str) -> (u32, u64) {
    let s = all
        .iter()
        .find(|s| s.0 == name)
        .unwrap_or_else(|| panic!("no site `{name}` in {all:?}"));
    (s.1, s.2)
}

fn drill(enums: &str, seq: &str, keep_extra: &str) -> String {
    format!(
        "{enums}

component Drill {{
    sync var stage = 0
    sync var cleanups = 0
    sync var presses = 0
    sync var mode = Mode.a
    var running: Task? = none

    fn seq() {{
{seq}
    }}

    fn keep_enum() {{
{keep_extra}
        let m = mode
        defer {{ cleanups += 5 }}
        wait 1s
        match m {{
            .a => {{ stage = 10 }}
            .b => {{ stage = 20 }}
            else => {{ stage = 30 }}
        }}
    }}

    on use(player: Player) {{
        running = start seq()
        running = start keep_enum()
    }}
}}
"
    )
}

const ONE_WAIT: &str = "        stage = 1
        wait 1s
        stage = 2
        wait 3s
        stage = 3";
const TWO_WAITS: &str = "        stage = 1
        wait 1s
        stage = 50
        wait 1s
        stage = 2
        wait 3s
        stage = 3";

/// Waits that say the same thing are a group: adding one changes the id of every
/// wait of the group, and of no other [W4, call C].
#[test]
fn adding_a_wait_of_the_same_text_retires_its_group_and_no_other() {
    let a = sites(&drill("enum Mode { a, b }", ONE_WAIT, ""), "Drill.seq");
    let b = sites(&drill("enum Mode { a, b }", TWO_WAITS, ""), "Drill.seq");
    let old = site(&a, "wait 1s").0;
    let (first, second) = (site(&b, "wait 1s").0, site(&b, "wait 1s#2").0);
    assert_ne!(old, first, "the first of two is not the only one");
    assert_ne!(old, second);
    assert_ne!(first, second);
    assert_eq!(site(&a, "wait 3s"), site(&b, "wait 3s"), "another group");
    assert_eq!(site(&a, "start"), site(&b, "start"));
}

/// An edit elsewhere keeps every id and layout: a `defer` added above, an enum
/// declared earlier (which moves the compiler's own numbers), a wait added in
/// another function [W6 b, c; call D].
#[test]
fn edits_elsewhere_keep_ids_and_layouts() {
    let base = sites(
        &drill("enum Mode { a, b }", ONE_WAIT, ""),
        "Drill.keep_enum",
    );
    let with_defer = sites(
        &drill(
            "enum Mode { a, b }",
            ONE_WAIT,
            "        if presses > 100 {\n            defer { cleanups += 7 }\n        }",
        ),
        "Drill.keep_enum",
    );
    assert_eq!(base, with_defer, "a `defer` in a block above");
    let with_enum = sites(
        &drill("enum Earlier { x, y }\nenum Mode { a, b }", ONE_WAIT, ""),
        "Drill.keep_enum",
    );
    assert_eq!(base, with_enum, "an enum declared earlier");
    let other_fn = sites(
        &drill("enum Mode { a, b }", TWO_WAITS, ""),
        "Drill.keep_enum",
    );
    assert_eq!(base, other_fn, "a wait added in another function");
}

/// A kept enum is in the layout by its name and its cases' names: reordering or
/// adding cases changes the layout, so a paused call is not resumed with a case
/// that now means another [W6 a; call D].
#[test]
fn an_enums_cases_are_part_of_a_layout_that_keeps_it() {
    let base = sites(
        &drill("enum Mode { a, b }", ONE_WAIT, ""),
        "Drill.keep_enum",
    );
    let reordered = sites(
        &drill("enum Mode { c, a, b }", ONE_WAIT, ""),
        "Drill.keep_enum",
    );
    let (id, layout) = site(&base, "wait 1s");
    let (id2, layout2) = site(&reordered, "wait 1s");
    assert_eq!(id, id2, "the wait says the same");
    assert_ne!(layout, layout2, "what it keeps does not mean the same");
    // A wait that keeps no enum is untouched.
    let a = sites(&drill("enum Mode { a, b }", ONE_WAIT, ""), "Drill.seq");
    let b = sites(&drill("enum Mode { c, a, b }", ONE_WAIT, ""), "Drill.seq");
    assert_eq!(a, b);
}

fn race(arms: &str) -> String {
    format!(
        "component Drill {{
    sync var stage = 0
    sync var presses = 0
    let patience = 3s
    var running: Task? = none

    fn hold() {{
        wait until presses >= 2
    }}

    fn hold_again(n: int) {{
        wait until presses >= n
    }}

    fn race() {{
        let winner = wait first {{
{arms}
        }}
        stage = winner
    }}

    on use(player: Player) {{ running = start race() }}
}}
"
    )
}

/// A `wait first` is named by what its arms wait for, in order: another call, or
/// the same arms swapped, is another site [W5; call C].
#[test]
fn a_race_is_named_by_its_arms() {
    let id = |arms: &str| {
        let all = sites(&race(arms), "Drill.race");
        let s = all
            .iter()
            .find(|s| s.0.starts_with("wait first"))
            .expect("the race");
        (s.1, s.2)
    };
    let r1 = id("            hold() => 2\n            patience => 3");
    let r2 = id("            hold_again(7) => 2\n            patience => 3");
    assert_ne!(r1.0, r2.0, "another call races");
    let r3 = id("            1s => 2\n            60s => 3");
    let r4 = id("            60s => 3\n            1s => 2");
    assert_ne!(r3.0, r4.0, "the arms swapped");
    let r5 = id("            1s => 20\n            60s => 30");
    assert_eq!(r3, r5, "what an arm gives is not what it waits for");
}

const TWO_FUNCTIONS: &str = "component T {
    sync var stage = 0
    sync var cleanups = 0
    var running: Task? = none

    fn go() {
        stage = 1
        defer { cleanups += 1 }
        wait 1s
        stage = 2
    }

    on use(player: Player) { running = start go() }
}
";

/// A resumed call whose frame is none of the function's sites fails the run; it
/// does not run from the function's first line [W5; call C].
#[test]
fn a_frame_that_matches_no_site_fails_the_run() {
    let c = compile(TWO_FUNCTIONS);
    let mut w = World::new(&c);
    w.tasks.push(Task {
        id: 99,
        stack: vec![FrameRec {
            function: suspend::function_id("T.go"),
            site: 0x1234_5678,
            layout: 0,
            bytes: vec![0; 16],
        }],
        wake_at: -1,
        every: false,
        cancelled: false,
        fresh: true,
    });
    match w.resume(99) {
        Err(Trap::Fault { reason, .. }) => {
            assert!(reason.contains("T.go"), "{reason}");
            assert!(reason.contains("wait"), "{reason}");
        }
        other => panic!("wanted a fault, got {other:?}"),
    }
    assert_eq!(w.int("T", "stage"), 0, "no line ran");
}

/// A task cancelled before its first lines run never runs them [W9; call E].
#[test]
fn a_task_cancelled_before_it_runs_never_runs() {
    let c = compile(TWO_FUNCTIONS);
    let mut w = World::new(&c);
    w.call("T.use", &PLAYER).unwrap();
    let id = w.tasks[0].id;
    w.cancel(id);
    assert_eq!(w.resume(id).unwrap(), Resumed::Cancelled);
    assert_eq!(w.int("T", "stage"), 0, "its first line did not run");
    assert_eq!(w.int("T", "cleanups"), 0, "it reached no defer");
    assert!(w.tasks.is_empty());
    // One not cancelled runs as before.
    w.call("T.use", &PLAYER).unwrap();
    w.run(100).unwrap();
    assert_eq!((w.int("T", "stage"), w.int("T", "cleanups")), (2, 1));
}
