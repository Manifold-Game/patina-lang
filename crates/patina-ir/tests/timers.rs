//! A timer's function (`on every`, rung 9, T5) as the PIR interpreter runs it. The
//! engine keeps when a timer runs next; what the compiler makes of `on every` is a
//! function (`<Component>.every <interval>#run`) that the host's timer system calls
//! for a due timer. It reads the interval, once and first, and asks the host
//! whether its code runs (`entity.timer_runs(interval)`): the host says no for an
//! interval that is no time above zero and for a timer the engine is only
//! starting, and keeps the interval to answer the engine with after the code.
//!
//! (When a timer was a paused call, these tests were of that call's waits and of
//! the clean-up that started the next call after a failed run. There is no paused
//! call now: when a timer runs, and what happens to one whose run failed, is the
//! engine's, and tested end to end.)

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use crate::support::compile;
use patina_interp::Val;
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

/// A world whose host says a timer's code runs when `runs` is set, and notes each
/// interval it is asked with.
fn world<'m>(
    c: &'m patina_interp::front::Compiled,
    runs: bool,
) -> (World<'m>, Rc<RefCell<Vec<f64>>>) {
    let mut w = World::new(c);
    let said: Rc<RefCell<Vec<f64>>> = Rc::default();
    let log = Rc::clone(&said);
    w.m.host.hook = Some(Box::new(move |name, args, _| match name {
        "Entity.timer_runs" => {
            // The entity (its handle and lasting id), then the interval.
            log.borrow_mut().push(args[2].f64());
            Some(vec![Val::I32(i32::from(runs))])
        }
        _ => None,
    }));
    (w, said)
}

#[test]
fn a_timers_interval_is_read_first_and_then_its_code_runs() {
    let c = compile(BEACON);
    let (mut w, said) = world(&c, true);
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 1);
    assert_eq!(*said.borrow(), [0.5]);
    // The interval is read once a run, before the code: the run that changes it
    // was asked with the old one, and the next run with the new.
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 2);
    assert_eq!(*said.borrow(), [0.5, 0.5]);
    w.call(RUN, &[]).unwrap();
    assert_eq!(*said.borrow(), [0.5, 0.5, 3.0]);
    // Nothing waits: a timer is no paused call.
    assert!(w.tasks.is_empty());
}

#[test]
fn a_timer_whose_code_is_not_to_run_runs_nothing() {
    // A timer the engine is only starting, or one whose interval is no time above
    // zero: the host says no, and has the interval it was asked with.
    let c = compile(BEACON);
    let (mut w, said) = world(&c, false);
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 0);
    assert_eq!(*said.borrow(), [0.5]);
}

#[test]
fn an_interval_is_said_as_it_is_and_the_host_judges_it() {
    // Zero, or less: the function asks with what it read. The host's timer system
    // judges it, says the words for it and answers the engine one second
    // (`patina-db/tests/timer_system.rs`).
    let c = compile(BEACON);
    let (mut w, said) = world(&c, false);
    w.set_var("Beacon", "gap", &[Val::F64(0.0)]);
    w.call(RUN, &[]).unwrap();
    assert_eq!(w.int("Beacon", "beats"), 0, "no code ran");
    assert_eq!(*said.borrow(), [0.0]);
}
