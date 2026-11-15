//! A timer's code (`on every`, rung 9, T5) as the PIR interpreter runs it. The
//! engine keeps when a timer runs next; what the compiler makes of `on every` is a
//! function (`<Component>.every <interval>#run`) that the host's timer system calls
//! for a due timer: the handler's code, then how long the interval is now
//! (`entity.timer_ran`). Asked first whether the engine is only starting the timer
//! (`entity.timer_starting`): then the code does not run.
//!
//! (When a timer was a paused call, these tests were of that call's waits and of
//! the clean-up that started the next call after a failed run. There is no paused
//! call now: when a timer runs, and what happens to one whose run failed, is the
//! engine's, and tested end to end.)

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::front::compile;
use patina_interp::world::World;

const BEACON: &str = "component Beacon {
    var gap = 0.5s
    sync var beats = 0

    on every gap {
        beats += 1
        if beats == 2 { gap = 3s }
    }
}
";

const RUN: &str = "Beacon.every gap#run";

/// A world whose host says a timer is starting when `starting` is set, and notes
/// each interval a timer's code ends with.
fn world<'m>(
    c: &'m patina_interp::front::Compiled,
    starting: bool,
) -> (World<'m>, Rc<RefCell<Vec<f64>>>) {
    let mut w = World::new(c);
    let said: Rc<RefCell<Vec<f64>>> = Rc::default();
    let log = Rc::clone(&said);
    w.m.host.hook = Some(Box::new(move |name, args, _| match name {
        "Entity.timer_starting" => Some(vec![Val::I32(i32::from(starting))]),
        "Entity.timer_ran" => {
            // The entity (its handle and lasting id), then the interval.
            log.borrow_mut().push(args[2].f64());
            Some(vec![])
        }
        _ => None,
    }));
    (w, said)
}

#[test]
fn a_timers_code_runs_and_then_says_its_interval() {
    let c = compile(BEACON);
    let (mut w, said) = world(&c, false);
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 1);
    assert_eq!(*said.borrow(), [0.5]);
    // The interval is read after the code: the run that changes it says the new
    // one.
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 2);
    assert_eq!(*said.borrow(), [0.5, 3.0]);
    // Nothing waits: a timer is no paused call.
    assert!(w.tasks.is_empty());
}

#[test]
fn a_timer_that_is_starting_says_its_interval_and_runs_nothing() {
    let c = compile(BEACON);
    let (mut w, said) = world(&c, true);
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 0);
    assert_eq!(*said.borrow(), [0.5]);
}

#[test]
fn an_interval_is_said_as_it_is_and_the_host_judges_it() {
    // Zero, or less: the function says what it read. The host's timer system
    // says the words for it and answers the engine one second
    // (`patina-db/tests/timer_system.rs`).
    let c = compile(BEACON);
    let (mut w, said) = world(&c, false);
    w.set_var("Beacon", "gap", &[Val::F64(0.0)]);
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 1, "its code ran");
    assert_eq!(*said.borrow(), [0.0]);
}

#[test]
fn a_timers_code_that_returns_early_still_says_its_interval() {
    let c = compile(
        "component Beacon {
    var gap = 0.5s
    sync var beats = 0

    on every gap {
        if beats >= 1 { return }
        beats += 1
    }
}
",
    );
    let (mut w, said) = world(&c, false);
    w.call(RUN, &[]).unwrap();
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 1);
    assert_eq!(*said.borrow(), [0.5, 0.5], "said at every way out");
}
