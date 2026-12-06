//! `on every` on the engine's entity timers [T5], run: the mod's timer system
//! (`patina.sys.timers`) as the interpreter runs it against a host that plays the
//! engine's part (`manifold:core/timers`: `take-due` hands the due rows, `ran` is
//! told each timer's interval).
//!
//! - `a_due_timer_runs_and_says_its_interval`: the interval is read first, the
//!   code runs, what it changed is written back, and the interval is answered in
//!   ticks; code that changes its own interval is felt at the next run. A timer
//!   whose code searches and reads nothing has no nested run.
//! - `a_starting_timer_runs_no_code`: a row the engine is only starting is answered
//!   its interval, and its code does not run.
//! - `on_start_runs_on_the_starting_row_alone` [D5]: `on start`'s code runs on
//!   the row the engine is starting, and on no other; either way the timer is
//!   answered the longest interval the engine keeps.
//! - `an_interval_that_is_no_time_runs_no_code`: it is said, where the interval is
//!   written, and answered a second.
//! - `the_timers_stop_at_one_of_the_ticks_limits`: a search the engine refuses for
//!   the tick's limit (`other("tick-limit")`) undoes that timer's run and stops the
//!   system; nothing fails, and the timers not answered are due next tick. A search
//!   refused for its own limits (`too-large`: too wide here) fails the run.
//! - `what_the_engine_is_told`: the declared timers and their system; a mod with no
//!   timer declares none and has no code for any.

mod review_backend_support;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::timers::{NO_INTERVAL, timer_id};
use review_backend_support::*;

/// Ticks a second, in these tests.
const RATE: i32 = 20;

const BEACON: &str = "component Beacon {
    let quick = 0.5s
    let slow = 2s
    sync var beats = 0
    fn gap() -> time {
        if beats > 1 { return slow }
        return quick
    }
    on every gap() {
        beats += 1
    }
}
";

const WATCH: &str = "component Enemy {
    sync var marks = 0
}
component Watch {
    sync var seen = 0
    on every 1s {
        seen += 1 + entity.nearby(Enemy, within: 12m).count
    }
}
";

/// One due timer's row, as the engine packs it.
fn row(entity: (u64, u64), component: u64, timer: u32, starting: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&entity.0.to_le_bytes());
    out.extend_from_slice(&entity.1.to_le_bytes());
    out.extend_from_slice(&component.to_le_bytes());
    out.extend_from_slice(&timer.to_le_bytes());
    out.extend_from_slice(&u32::from(starting).to_le_bytes());
    out
}

/// A host with `entities` fresh, that hands `due` at every `take-due` and takes
/// every `ran`.
fn host(decls: &Value, entities: &[u64], due: Vec<u8>) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    h.tick_rate = RATE;
    for e in entities {
        fresh(&mut h, decls, *e, false);
    }
    h.on("manifold:core/timers#take-due", move |cx, args| {
        assert_eq!(args[0].i32(), 4096, "all that are due");
        let rp = args[1].i32() as u32;
        let at = cx.alloc(&due);
        cx.u32(rp, at);
        cx.u32(rp + 4, due.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/timers#ran", |_, _| Ok(vec![Val::I32(0)]));
    h
}

/// Every `ran` the host was told: the entity, the component, the timer, the
/// interval in ticks. (The last argument is the meter's, and zero from the mod.)
fn ran(h: &Scripted) -> Vec<(u64, u64, u32, u32)> {
    h.asked("manifold:core/timers#ran")
        .iter()
        .map(|a| {
            assert_eq!(a.args[4].i64(), 0, "the fuel is the meter's to write");
            (
                a.args[0].i64() as u64,
                a.args[1].i64() as u64,
                a.args[2].i32() as u32,
                a.args[3].i32() as u32,
            )
        })
        .collect()
}

/// The mod's declared timers: each (id, component, name, line).
fn timers(decls: &Value) -> Vec<(u32, String, String, u32)> {
    items(at(decls, "script.entity_timers"))
        .iter()
        .map(|t| {
            (
                uint(at(t, "id")) as u32,
                text(at(t, "component")).to_string(),
                text(at(t, "name")).to_string(),
                uint(at(t, "line")) as u32,
            )
        })
        .collect()
}

fn system(run: &mut Run<'_>) -> Result<(), patina_interp::Trap> {
    run.call("patina.sys.timers", &[Val::I32(1)]).map(|_| ())
}

const A: (u64, u64) = (7, 700);

#[test]
fn a_due_timer_runs_and_says_its_interval() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("b.pta", BEACON)]));
    let decls = declared(&backend, &linked);
    let id = timers(&decls)[0].0;
    let h = host(&decls, &[A.0], row(A, part("beacon"), id, false));
    let mut run = Run::new(&linked, h);
    let beats = |run: &mut Run<'_>| {
        run.host()
            .written(A.0, part("beacon--public"))
            .last()
            .map(|w| w.bytes.clone())
    };
    // The interval is read, half a second, and its code runs.
    system(&mut run).unwrap();
    assert_eq!(beats(&mut run), Some(Bytes::default().int(1).done()));
    assert_eq!(ran(run.host()), [(A.0, part("beacon"), id, 10)]);
    // Again: this run's code makes the interval two seconds. The interval was
    // read before the code, so this run is answered half a second still, and
    // the next run two.
    system(&mut run).unwrap();
    assert_eq!(beats(&mut run), Some(Bytes::default().int(2).done()));
    assert_eq!(ran(run.host())[1], (A.0, part("beacon"), id, 10));
    system(&mut run).unwrap();
    assert_eq!(beats(&mut run), Some(Bytes::default().int(3).done()));
    assert_eq!(ran(run.host())[2], (A.0, part("beacon"), id, 40));
    // Its code searches and reads nothing: it runs in no nested run of its own.
    assert!(run.host().journal.is_empty(), "{:?}", run.host().journal);
}

#[test]
fn a_starting_timer_runs_no_code() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("b.pta", BEACON)]));
    let decls = declared(&backend, &linked);
    let id = timers(&decls)[0].0;
    let h = host(&decls, &[A.0], row(A, part("beacon"), id, true));
    let mut run = Run::new(&linked, h);
    system(&mut run).unwrap();
    // The interval is answered, for the engine to put the first run in.
    assert_eq!(ran(run.host()), [(A.0, part("beacon"), id, 10)]);
    assert_eq!(
        run.host().parts[&(A.0, part("beacon--public"))],
        Bytes::default().int(0).done(),
        "no beat"
    );
}

const LANTERN: &str = "component Lantern {
    sync var lit = 0
    on start {
        lit += 1
    }
}
";

#[test]
fn on_start_runs_on_the_starting_row_alone() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("l.pta", LANTERN)]));
    let decls = declared(&backend, &linked);
    let named: Vec<String> = timers(&decls).into_iter().map(|t| t.2).collect();
    assert_eq!(named, ["Lantern.start"]);
    let id = timers(&decls)[0].0;
    let lit = |run: &mut Run<'_>| {
        run.host()
            .written(A.0, part("lantern--public"))
            .last()
            .map(|w| w.bytes.clone())
    };
    // The starting row: the code runs, once.
    let h = host(&decls, &[A.0], row(A, part("lantern"), id, true));
    let mut run = Run::new(&linked, h);
    system(&mut run).unwrap();
    assert_eq!(lit(&mut run), Some(Bytes::default().int(1).done()));
    assert_eq!(
        ran(run.host()),
        [(A.0, part("lantern"), id, i32::MAX as u32)]
    );
    // Any later row: nothing runs.
    let h = host(&decls, &[A.0], row(A, part("lantern"), id, false));
    let mut run = Run::new(&linked, h);
    system(&mut run).unwrap();
    assert_eq!(lit(&mut run), None, "no write");
    assert_eq!(
        ran(run.host()),
        [(A.0, part("lantern"), id, i32::MAX as u32)]
    );
}

#[test]
fn an_interval_that_is_no_time_runs_no_code() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("b.pta", BEACON)]));
    let decls = declared(&backend, &linked);
    let id = timers(&decls)[0].0;
    for (quick, starting) in [(0.0, false), (-1.0, false), (f64::NAN, false), (0.0, true)] {
        let mut h = host(&decls, &[A.0], row(A, part("beacon"), id, starting));
        h.parts.insert(
            (A.0, part("beacon--settings")),
            Bytes::default().float(quick).float(2.0).done(),
        );
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = std::rc::Rc::clone(&said);
        h.on("manifold:core/diagnostics#log", move |cx, args| {
            heard
                .borrow_mut()
                .push((args[0].i32(), cx.text(args[1], args[2]), args[3].i32()));
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        system(&mut run).unwrap();
        // Said once, as a warning, at a place in the source; and the timer looks
        // again in a second.
        let said = said.borrow();
        assert_eq!(said.len(), 1, "{quick}: {said:?}");
        assert_eq!(said[0].1, NO_INTERVAL);
        assert_eq!(
            (said[0].0, said[0].2),
            (3, 1),
            "a warning, at a mapped site"
        );
        assert_eq!(
            ran(run.host()),
            [(A.0, part("beacon"), id, RATE as u32)],
            "{quick}"
        );
        // No code ran: a rate of zero means never.
        assert_eq!(
            run.host().parts[&(A.0, part("beacon--public"))],
            Bytes::default().int(0).done(),
            "{quick}"
        );
        assert!(run.host().written(A.0, part("beacon--public")).is_empty());
    }
}

/// An entity's row for a read of its place: the one asked for, at the origin.
fn places(h: &mut Scripted) {
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let rp = args[3].i32() as u32;
        let asked = cx.mem.read(args[0].i32() as u32, 8).unwrap().to_vec();
        let handle = u64::from_le_bytes(asked.try_into().unwrap());
        let mut out = Vec::new();
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(&handle.to_le_bytes());
        out.extend_from_slice(&(handle * 100).to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&[0u8; 24]);
        out.extend_from_slice(&[0u8; 8]);
        cx.list_at(rp, 0, 4, &out);
        Ok(vec![])
    });
}

#[test]
fn the_timers_stop_at_one_of_the_ticks_limits() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("w.pta", WATCH)]));
    let decls = declared(&backend, &linked);
    let id = timers(&decls)[0].0;
    let towers: [(u64, u64); 3] = [(7, 700), (8, 800), (9, 900)];
    let due: Vec<u8> = towers
        .iter()
        .flat_map(|t| row(*t, part("watch"), id, false))
        .collect();
    // The engine answers the mod's first `allowed` searches of the tick and
    // refuses every one after it: at the tick's limit `other("tick-limit")`
    // (`query-error` case 3; this engine says `tick_limit_refused`, final list
    // D01), else for the search's own limits `too-large`, with the limit.
    let searches = |h: &mut Scripted, allowed: usize, tick_limit: bool| {
        let mut made = 0;
        h.on("manifold:entity/entity#offering", move |cx, args| {
            let rp = args[1].i32() as u32;
            made += 1;
            if made > allowed {
                cx.u64(rp, 0);
                cx.u64(rp + 8, 0);
                cx.u8(rp, 1);
                if tick_limit {
                    let code = b"tick-limit";
                    let at = cx.alloc(code);
                    cx.u8(rp + 4, 3);
                    cx.u32(rp + 8, at);
                    cx.u32(rp + 12, code.len() as u32);
                } else {
                    cx.u8(rp + 4, 0);
                    cx.u32(rp + 8, 4096);
                }
            } else {
                // One enemy found.
                let found: Vec<u8> = [21u64, 2100, part("enemy")]
                    .into_iter()
                    .flat_map(u64::to_le_bytes)
                    .collect();
                cx.list_at(rp, 0, 4, &found);
                cx.u32(rp + 8, 1);
            }
            Ok(vec![])
        });
    };
    let mut h = host(&decls, &[7, 8, 9, 21], due.clone());
    places(&mut h);
    searches(&mut h, 1, true);
    let mut run = Run::new(&linked, h);
    system(&mut run).expect("nothing fails at the tick's limit");
    let seen =
        |run: &mut Run<'_>, handle: u64| run.host().parts[&(handle, part("watch--public"))].clone();
    // The first tower ran and is answered. The second met the limit: its run is
    // undone and it is not answered, and the third was never run. Both are due
    // next tick, and nothing was said.
    assert_eq!(ran(run.host()), [(7, part("watch"), id, RATE as u32)]);
    assert_eq!(seen(&mut run, 7), Bytes::default().int(2).done());
    assert_eq!(seen(&mut run, 8), Bytes::default().int(0).done());
    assert_eq!(seen(&mut run, 9), Bytes::default().int(0).done());
    assert_eq!(
        run.host().journal,
        ["begin", "commit", "begin", "rollback"],
        "each in a nested run of its own; the one that met the limit rolled back"
    );
    assert_eq!(run.host().asked("manifold:entity/entity#offering").len(), 2);
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);

    // The next tick the engine hands the two that are left, and the limit is not
    // met: both run.
    let mut h = host(&decls, &[7, 8, 9, 21], due[32..].to_vec());
    places(&mut h);
    searches(&mut h, 64, true);
    let mut run = Run::new(&linked, h);
    system(&mut run).unwrap();
    assert_eq!(
        ran(run.host()),
        [
            (8, part("watch"), id, RATE as u32),
            (9, part("watch"), id, RATE as u32)
        ]
    );

    // A search wider than the engine searches is refused `too-large`, the
    // search's own limit and no limit of the tick: the run fails, with words.
    let wide = WATCH.replace("12m", "300m");
    let linked = review_backend_support::linked(build(&backend, &[("w.pta", &wide)]));
    let decls = declared(&backend, &linked);
    let id = timers(&decls)[0].0;
    let mut h = host(&decls, &[7, 21], row(towers[0], part("watch"), id, false));
    places(&mut h);
    searches(&mut h, 0, false);
    let mut run = Run::new(&linked, h);
    assert!(system(&mut run).is_err(), "a search too wide fails the run");
    let failing = run.host().failing.join("\n");
    assert!(failing.contains("an area reaching past 256 m"), "{failing}");
    assert!(ran(run.host()).is_empty());
}

#[test]
fn what_the_engine_is_told() {
    let Some(backend) = backend() else { return };
    let both = format!(
        "{BEACON}{}",
        WATCH.replace(
            "    on every 1s {",
            "    on every 1s {\n        seen += 100\n    }\n    on every 1s {"
        )
    );
    let linked = linked(build(&backend, &[("t.pta", &both)]));
    let decls = declared(&backend, &linked);
    let line = |needle: &str, nth: usize| {
        both.lines()
            .enumerate()
            .filter(|(_, l)| l.contains(needle))
            .nth(nth)
            .map(|(i, _)| i as u32 + 1)
            .unwrap()
    };
    // A timer is named by its component and its interval as written (and which,
    // of two written alike); its number is from that name.
    // (The interval as written, its words a space apart.)
    let names = ["Beacon.every gap ( )", "Watch.every 1s", "Watch.every 1s#2"];
    assert_eq!(
        timers(&decls),
        [
            (
                timer_id(names[0]),
                format!("{MOD}:beacon"),
                names[0].to_string(),
                line("on every gap()", 0)
            ),
            (
                timer_id(names[1]),
                format!("{MOD}:watch"),
                names[1].to_string(),
                line("on every 1s", 0)
            ),
            (
                timer_id(names[2]),
                format!("{MOD}:watch"),
                names[2].to_string(),
                line("on every 1s", 1)
            ),
        ]
    );
    assert_eq!(text(at(&decls, "script.timer_system")), "patina_timers");
    let systems: Vec<&str> = items(at(&decls, "server"))
        .iter()
        .flat_map(|m| items(at(m, "systems")))
        .map(|s| text(at(s, "name")))
        .collect();
    assert!(systems.contains(&"patina_timers"), "{systems:?}");
    // No paused call and no saved field stands behind a timer.
    assert!(matches!(at(&decls, "tasks"), Value::Option(None)));
    assert_eq!(
        schema_of(&decls, "beacon--public")
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["beats"]
    );

    // A mod with no timer: none declared, no system, and no code for any.
    let plain = "component Counter {
    sync var count = 0
    on use(by: Entity) {
        count += 1
    }
}
";
    let linked = review_backend_support::linked(build(&backend, &[("c.pta", plain)]));
    let decls = declared(&backend, &linked);
    assert!(timers(&decls).is_empty());
    assert_eq!(text(at(&decls, "script.timer_system")), "");
    assert!(
        !linked
            .pir
            .functions
            .iter()
            .any(|f| f.name.starts_with("patina.timer.") || f.name == "patina.sys.timers"),
        "no timer code"
    );
}
