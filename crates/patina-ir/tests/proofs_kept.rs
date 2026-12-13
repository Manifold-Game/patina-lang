//! Proofs of decided rules (`docs/decisions.md`) the toy's conformance programs can't
//! show, because the toy keeps no amounts, has no handles and can't hand a paused call
//! a frame of its choosing: run by the interpreter over the core's lowering, on the
//! toy's prelude with a profile that adds what the rule needs (a conserved kind, a
//! carrier handle). The interpreter's world plays the host: it keeps the amounts a
//! run holds, and keeps and hands back a paused call's frames.

mod support;

use std::sync::Arc;

use patina_interp::front::{Compiled, Front};
use patina_interp::world::World;
use patina_interp::{Trap, Val};
use patina_sema::dialect::DataOnlyDialect;
use patina_sema::surface::SurfaceProfile;

/// The toy's prelude and profile (its `Vec3` too), with a kind of conserved amount
/// (`points Gems`) and a carrier handle (`Thing`), and without the generic backend's
/// limits: the rules here are the core's, for a host that keeps amounts and handles.
fn front() -> Front {
    front_with("")
}

/// [`front`] with more of the host's prelude after the toy's: a member the toy
/// doesn't have.
fn front_with(more: &str) -> Front {
    let surface = SurfaceProfile::parse(
        r#"{
          "version": 1,
          "kinds": {
            "actor": { "class": "attached", "shape": "body", "hears": { "forms": ["tick"] } },
            "points": { "class": "conserved", "shape": "bare" }
          },
          "sides": { "stage": { "role": "authority" } },
          "handler_forms": { "tick": { "class": "every_tick" } },
          "types": {
            "reprs": {
              "vec3": { "name": "Vec3", "flat": ["f64", "f64", "f64"], "vector": true, "plain": true }
            },
            "handles": { "Thing": "carrier" },
            "roles": { "place": "Vec3" }
          },
          "reserved": ["actor", "points"],
          "words": { "holder": "actor", "holders": "actors", "host": "toy", "host's": "toy's" },
          "lowering": {
            "members": {
              "toy:console": { "inline": "nothing" },
              "toy:store": { "inline": "nothing" },
              "toy:clock": { "inline": "nothing" },
              "toy:vec.east": { "inline": { "direction": [1, 0, 0] } },
              "toy:vec.up": { "inline": { "direction": [0, 1, 0] } },
              "toy:vec.south": { "inline": { "direction": [0, 0, 1] } }
            }
          }
        }"#,
    )
    .expect("the profile");
    Front::new(
        format!("{}\n{more}", patina_toy::ToyHost.prelude_source().text),
        surface,
        Arc::new(DataOnlyDialect),
    )
}

fn compiled(src: &str) -> Compiled {
    front().compile(src)
}

fn printed(w: &World<'_>) -> Vec<String> {
    w.m.host.printed.iter().map(|(_, s)| s.clone()).collect()
}

const PAUSED: &str = "actor R {
    var first_lines = 0
    var after = 0

    pub fn go() {
        first_lines += 1
        wait 1s
        after += 1
    }
}
";

/// A resumed call whose saved frame is none of its function's waits fails the run at
/// once; it never runs from the function's first line.
#[test]
fn a_frame_that_matches_no_wait_fails_the_run_and_never_runs_the_first_line() {
    let c = compiled(PAUSED);
    let mut w = World::new(&c);
    let id = w.start("R.go", &[]).unwrap().expect("it waits");
    assert_eq!(w.int("R", "first_lines"), 1);
    // The host hands it back a frame at a wait this code doesn't have.
    for f in &mut w.tasks[0].stack {
        f.site ^= 0x5a5a_5a5a;
    }
    match w.resume(id) {
        Err(Trap::Fault { reason, .. }) => assert!(
            reason.contains("resumed at a wait this code does not have"),
            "{reason}"
        ),
        other => panic!("a frame that matches no wait must fail the run, not {other:?}"),
    }
    assert_eq!(
        w.int("R", "first_lines"),
        1,
        "it never ran from its first line"
    );
    assert_eq!(w.int("R", "after"), 0, "nor from any wait");
    // The same frame, as kept, goes on where it paused.
    let mut w = World::new(&c);
    let id = w.start("R.go", &[]).unwrap().expect("it waits");
    w.m.host.now = 20;
    w.resume(id).unwrap();
    assert_eq!((w.int("R", "first_lines"), w.int("R", "after")), (1, 1));
}

const AWAY: &str = "actor A {
    var woke = 0

    pub fn go() {
        defer {
            print(\"defer ran\")
        }
        wait 1s
        woke += 1
        wait 1s
        woke += 1
    }
}
";

/// A paused call waits with its owner: while the owner is away the host resumes
/// nothing of it, and that cancels nothing (no `defer` runs). Back long after its
/// time, it wakes once, doesn't catch up, and its next wait counts from then.
#[test]
fn an_owner_away_and_back_wakes_its_call_once_and_its_next_wait_counts_from_then() {
    let c = compiled(AWAY);
    let mut w = World::new(&c);
    w.start("A.go", &[]).unwrap().expect("it waits");
    assert_eq!(w.tasks[0].wake_at, 20, "due a second (20 ticks) on");
    // Away: the host resumes nothing of it for 500 ticks.
    w.m.host.now = 500;
    assert!(printed(&w).is_empty(), "going away runs no `defer`");
    // Back: one resume, which runs it to its next wait, counted from now.
    w.run_due().unwrap();
    assert_eq!(w.int("A", "woke"), 1, "it woke once");
    assert_eq!(
        w.tasks[0].wake_at, 520,
        "its next wait counts from its return"
    );
    w.run_due().unwrap();
    assert_eq!(
        w.int("A", "woke"),
        1,
        "it doesn't catch up on the waits it missed"
    );
    w.m.host.now = 520;
    w.run_due().unwrap();
    assert_eq!(w.int("A", "woke"), 2);
    assert_eq!(
        printed(&w),
        ["defer ran"],
        "its `defer` runs once, when it ends"
    );
}

const AMOUNTS: &str = "points Gems

actor Purse {
    var held: Gems = Gems.zero

    pub fn short() {
        let found = Gems.mint(5, reason: \"found\")
        let more = found.split(9)
        held.merge(found)
        held.merge(more)
    }

    pub fn nothing() -> int {
        let found = Gems.mint(5, reason: \"found\")
        let none = found.split(0)
        let also = found.split(0)
        print(\"split off {none.value}, left {found.value}\")
        found.merge(none)
        also.burn(\"nothing at all\")
        print(\"after a merge and a burn of nothing, {found.value}\")
        held.merge(found)
        return held.value
    }
}
";

/// `split` of a value the run holds can't fail, so nothing handles it: asking for
/// more than it holds fails the run at the line, saying both numbers.
#[test]
fn a_runs_split_of_more_than_it_holds_fails_the_run_with_both_numbers() {
    let c = compiled(AMOUNTS);
    let mut w = World::new(&c);
    match w.call("Purse.short", &[]) {
        Err(Trap::Fault { reason, line, .. }) => {
            assert_eq!(
                reason, "`found` holds 5 gems and can't give 9.",
                "both numbers"
            );
            assert_eq!(line, 8, "at the split's line");
        }
        other => panic!("the split must fail the run, not {other:?}"),
    }
}

/// None of an amount is a value of its own: a split of 0 gives it at once, and a
/// merge or a burn of it does nothing.
#[test]
fn an_amount_of_nothing_splits_merges_and_burns_to_no_change() {
    let c = compiled(AMOUNTS);
    let mut w = World::new(&c);
    let out = w.call("Purse.nothing", &[]).expect("nothing fails");
    assert_eq!(out, [Val::I64(5)]);
    assert_eq!(
        printed(&w),
        [
            "split off 0, left 5",
            "after a merge and a burn of nothing, 5",
        ]
    );
}

/// A `for` over a list may `wait` inside it; over a list of the host's handles it
/// may not, since one gone while it waits would move the items after it (P0819).
#[test]
fn a_loop_over_handles_may_not_wait_and_one_over_numbers_may() {
    let codes = |src: &str| -> Vec<String> {
        front()
            .diagnostics(src)
            .into_iter()
            .filter(|d| d.is_error())
            .map(|d| d.code.to_string())
            .collect()
    };
    let handles = "actor V {
    fn visit(things: [Thing]) {
        for t in things {
            wait 1s
        }
    }
}
";
    assert_eq!(codes(handles), ["P0819"]);
    let numbers = "actor V {
    fn visit(steps: [int]) {
        for s in steps {
            wait 1s
        }
    }
}
";
    assert_eq!(codes(numbers), Vec::<String>::new());
}

/// A host member that can fail (`Store.take`), for a nested run the host's call
/// opens.
const TAKES: &str = "enum Refusal { short, closed }

host fn Store.take(n: int) -> int fails Refusal = \"Store.take\"
";

const TAKE: &str = "actor Bank {
    var balance = 10
    var seen: [string: int] = [:]

    fn ask() -> int {
        balance -= 4
        seen[\"asks\", or: 0] += 1
        seen[\"last\"] = balance
        return 4
    }

    pub fn go() -> int {
        seen[\"asks\"] = 0
        let got = store.take(ask()) ?? -1
        print(\"got {got}, balance {balance}, asks {seen[\"asks\"] ?? -1}, {seen.count} seen\")
        return balance
    }
}
";

/// A host call that can fail and the work of its arguments are one nested run
/// [A2]: when the host answers with a failure, what the arguments did to the run's
/// vars, a map's replaced value included, is undone with it; when it answers with
/// a value, it is kept.
#[test]
fn a_failed_host_call_undoes_the_work_of_its_arguments() {
    let c = front_with(TAKES).compile(TAKE);
    for (fails, want) in [
        (true, "got -1, balance 10, asks 0, 1 seen"),
        (false, "got 7, balance 6, asks 1, 2 seen"),
    ] {
        let mut w = World::new(&c);
        w.m.host.hook = Some(Box::new(move |name, _, _| {
            (name == "Store.take").then(|| {
                if fails {
                    vec![Val::I32(0), Val::I64(0)]
                } else {
                    vec![Val::I32(-1), Val::I64(7)]
                }
            })
        }));
        w.call("Bank.go", &[]).expect("the failure is handled");
        assert_eq!(printed(&w), [want], "the host's call failed: {fails}");
    }
}
