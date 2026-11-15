//! What a call onto another entity's component reads and writes (the follow-up to
//! rung 8, `docs/slice-8-report.md`): only the parts its function touches, by the
//! summary the checker makes of it (`patina_sema::access`); and when a caller's
//! own frames must still go to the host around such a call.
//!
//! Each test runs the linked module on a scripted host and reads what the host was
//! asked: a part that is not read is never asked for, and one that is not written
//! back is never written.

mod review_backend_support;

use std::collections::BTreeMap;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const USER: (u64, u64) = (7, 700);
const OTHER: (u64, u64) = (51, 5100);

/// A host on which both entities carry every part the mod declares, fresh.
fn host(backend: &patina_manifold::Backend, linked: &patina_manifold::Linked) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    let decls = declared(backend, linked);
    fresh(&mut h, &decls, USER.0, false);
    fresh(&mut h, &decls, OTHER.0, false);
    h
}

/// How often each part of `entity` was read and written during the run, by its
/// local id (`meter--public`).
fn asked(
    run: &mut Run<'_>,
    entity: u64,
    locals: &[&str],
) -> (BTreeMap<String, usize>, BTreeMap<String, usize>) {
    let name_of = |id: u64| {
        locals
            .iter()
            .find(|l| part(l) == id)
            .map_or_else(|| format!("{id:#x}"), |l| l.to_string())
    };
    let (mut reads, mut writes) = (BTreeMap::new(), BTreeMap::new());
    for a in &run.host().log {
        let to = if a.name.ends_with(".read-entity-component") {
            &mut reads
        } else if a.name.ends_with(".write-entity-component")
            || a.name.ends_with(".insert-entity-component")
        {
            &mut writes
        } else {
            continue;
        };
        // The bundle, the entity, the part's type.
        if a.args[1].i64() as u64 == entity {
            *to.entry(name_of(a.args[2].i64() as u64)).or_default() += 1;
        }
    }
    (reads, writes)
}

fn counts(pairs: &[(&str, usize)]) -> BTreeMap<String, usize> {
    pairs.iter().map(|(k, n)| (k.to_string(), *n)).collect()
}

const METER: &str = "component Meter {
    let step = 2
    sync var total = 0
    var secret = 0

    pub fn peek() -> int {
        return total
    }
    pub fn add() {
        total += step
    }
    pub fn hide() {
        secret += 1
    }
    pub fn idle() { }
}
component Peeks {
    sync var seen = 0
    on use(by: Entity with Meter) {
        seen = by.Meter.peek()
    }
}
component Adds {
    on use(by: Entity with Meter) {
        by.Meter.add()
    }
}
component Hides {
    on use(by: Entity with Meter) {
        by.Meter.hide()
    }
}
component Idles {
    on use(by: Entity with Meter) {
        by.Meter.idle()
    }
}
";

const METER_PARTS: [&str; 3] = ["meter", "meter--public", "meter--settings"];

/// A call onto another entity's component reads the parts its function uses and
/// writes back the parts it may change: a function that reads a synced var does
/// not read the settings or the plain vars, one that changes nothing writes
/// nothing, and one with an empty body only learns that the component is there.
#[test]
fn a_call_reads_and_writes_the_parts_its_function_touches() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("meter.pta", METER)]));
    let on_meter = |caller: &str| {
        let mut run = Run::new(&linked, host(&backend, &linked));
        run.dispatch(caller, "use", USER, OTHER)
            .unwrap_or_else(|e| panic!("{caller}: {e:?}"));
        asked(&mut run, OTHER.0, &METER_PARTS)
    };
    // The base part is read twice only to learn the entity carries a Meter: by
    // the handler, whose `by` is an `Entity with Meter`, and by the call. It holds
    // `secret`, which only `hide` uses.
    assert_eq!(
        on_meter("Peeks"),
        (counts(&[("meter", 2), ("meter--public", 1)]), counts(&[])),
        "`peek` reads the synced var and writes nothing"
    );
    assert_eq!(
        on_meter("Adds"),
        (
            counts(&[("meter", 2), ("meter--public", 1), ("meter--settings", 1)]),
            counts(&[("meter--public", 1)])
        ),
        "`add` reads a setting and changes the synced var"
    );
    assert_eq!(
        on_meter("Hides"),
        (counts(&[("meter", 3)]), counts(&[("meter", 1)])),
        "`hide` touches the plain var alone"
    );
    assert_eq!(
        on_meter("Idles"),
        (counts(&[("meter", 2)]), counts(&[])),
        "an empty function reads nothing but that the component is there"
    );
}

const LAMP: &str = "component Lamp {
    sync var lit = false
    pub fn light() {
        lit = true
    }
}
component Switch {
    sync var presses = 0
    on use(by: Entity with Lamp) {
        presses += 1
        by.Lamp.light()
        presses += 1
    }
}
";

/// A callee whose code stays on its own entity cannot see the caller's vars, so
/// the caller's frames stay where they are across the call: its var is written
/// once, at the end of its run, with both of its changes.
#[test]
fn a_callee_that_stays_on_its_entity_leaves_the_callers_frames_alone() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("lamp.pta", LAMP)]));
    let mut run = Run::new(&linked, host(&backend, &linked));
    run.dispatch("Switch", "use", USER, OTHER).unwrap();
    let (reads, writes) = asked(&mut run, USER.0, &["switch", "switch--public", "lamp"]);
    assert_eq!(
        writes,
        counts(&[("switch--public", 1)]),
        "written once, not before the call and again after"
    );
    assert_eq!(
        reads.get("switch--public"),
        Some(&1),
        "and not read again after the call: {reads:?}"
    );
    assert_eq!(
        run.host()
            .written(USER.0, part("switch--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().int(2).done(),
        "both changes"
    );
    assert_eq!(
        run.host()
            .written(OTHER.0, part("lamp--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().byte(1).done()
    );
}

const ECHO: &str = "component Echo {
    sync var heard = 0
    pub fn note() {
        heard += 1
    }
    on use(by: Entity with Echo) {
        heard += 10
        by.Echo.note()
        // What the call added is there to read.
        if heard == 11 {
            heard += 100
        }
    }
}
";

/// The same callee called on the caller's own entity works on the caller's vars:
/// there the frames go to the host before the call and are read again after, and
/// neither side's change is lost.
#[test]
fn a_call_onto_the_callers_own_entity_still_shares_its_vars() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("echo.pta", ECHO)]));
    let heard = |run: &mut Run<'_>, entity: u64| {
        run.host()
            .written(entity, part("echo--public"))
            .last()
            .map(|w| w.bytes.clone())
    };
    // Used by itself: 10, the callee's 1 on the same var, then 100 for reading 11.
    let mut run = Run::new(&linked, host(&backend, &linked));
    run.dispatch("Echo", "use", USER, USER).unwrap();
    assert_eq!(
        heard(&mut run, USER.0),
        Some(Bytes::default().int(111).done())
    );
    // Used by another: each entity keeps its own.
    let mut run = Run::new(&linked, host(&backend, &linked));
    run.dispatch("Echo", "use", USER, OTHER).unwrap();
    assert_eq!(
        heard(&mut run, USER.0),
        Some(Bytes::default().int(10).done())
    );
    assert_eq!(
        heard(&mut run, OTHER.0),
        Some(Bytes::default().int(1).done())
    );
}

const CHAIN: &str = "component Gauge {
    sync var level = 0
    pub fn fill() {
        level += 5
    }
}
component Pump {
    needs gauge: Gauge
    let rate = 3
    sync var strokes = 0
    var worn = 0
    pub fn stroke() {
        strokes += rate
        gauge.fill()
    }
    pub fn wait_then_stroke() {
        wait 1s
        strokes += 1
    }
}
component Hand {
    on use(by: Entity with Pump) {
        by.Pump.stroke()
    }
}
";

/// A summary is closed over what a function calls: a function of a needed
/// component, called by the callee, has its parts read and written too; a part
/// nothing in the chain touches (`worn`) is not.
#[test]
fn what_a_function_calls_is_part_of_what_it_touches() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("chain.pta", CHAIN)]));
    let mut run = Run::new(&linked, host(&backend, &linked));
    run.dispatch("Hand", "use", USER, OTHER).unwrap();
    let (reads, writes) = asked(
        &mut run,
        OTHER.0,
        &[
            "pump",
            "pump--public",
            "pump--settings",
            "gauge",
            "gauge--public",
        ],
    );
    assert_eq!(
        writes,
        counts(&[("pump--public", 1), ("gauge--public", 1)]),
        "{reads:?}"
    );
    // `pump` (which holds `worn`) and `gauge` are read only to learn the entity
    // carries them: `pump` by the handler and by the call, `gauge` by the call.
    assert_eq!(
        reads,
        counts(&[
            ("pump", 2),
            ("pump--public", 1),
            ("pump--settings", 1),
            ("gauge", 1),
            ("gauge--public", 1)
        ])
    );
}

const RELAY: &str = "component Lamp {
    sync var lit = 0
    pub fn light() {
        lit += 1
    }
}
component Relay {
    sync var passed = 0
    pub fn pass(to: Entity with Lamp) {
        passed += 1
        to.Lamp.light()
    }
}
component Switch {
    sync var presses = 0
    on use(by: Entity with Relay) {
        presses += 1
        if let lamp: Entity with Lamp = by {
            by.Relay.pass(to: lamp)
        }
        presses += 1
    }
}
component Panel {
    needs lamp: Lamp
    sync var presses = 0
    on use(by: Entity with Relay) {
        presses += 1
        if let other: Entity with Lamp = by {
            by.Relay.pass(to: other)
        }
        presses += 1
    }
}
";

/// A callee whose code reaches further, but only to components the caller holds
/// no frame of (the relay reaches a lamp; the switch's run holds only the
/// switch), leaves the caller's frames where they are, as one that stays does.
#[test]
fn a_callee_that_reaches_only_what_the_caller_does_not_hold_leaves_its_frames_alone() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("relay.pta", RELAY)]));
    let mut run = Run::new(&linked, host(&backend, &linked));
    run.dispatch("Switch", "use", USER, OTHER).unwrap();
    let (reads, writes) = asked(&mut run, USER.0, &["switch", "switch--public"]);
    assert_eq!(
        writes,
        counts(&[("switch--public", 1)]),
        "written once, with both changes"
    );
    assert_eq!(reads.get("switch--public"), Some(&1), "{reads:?}");
    assert_eq!(
        run.host()
            .written(OTHER.0, part("lamp--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().int(1).done(),
        "the lamp was lit"
    );
}

/// The same call from a run that holds a frame of a component the callee's code
/// can touch (the panel needs a lamp on its own entity) sends the caller's frames
/// to the host before it and reads them again after: the chain could come back.
#[test]
fn a_callee_that_may_touch_what_the_caller_holds_still_shares_its_frames() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("relay.pta", RELAY)]));
    let mut run = Run::new(&linked, host(&backend, &linked));
    run.dispatch("Panel", "use", USER, OTHER).unwrap();
    let (_, writes) = asked(
        &mut run,
        USER.0,
        &["panel", "panel--public", "lamp", "lamp--public"],
    );
    assert_eq!(
        writes.get("panel--public"),
        Some(&2),
        "before the call and at the end: {writes:?}"
    );
}
