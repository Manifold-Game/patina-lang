//! Host refusals (review finding BK8): a host call that answers with an error
//! fails the run at the line, with the reason; it used to be ignored for `tell`,
//! sounds, entity ops, and a task's `cancel`, `pause` and `finish`. Each is run
//! against a scripted host that refuses. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::{Cx, Scripted};
use patina_interp::{Trap, Val};
use review_backend_support::*;

/// A host function a test hands in, for one reading's answer.
type HostFn = Box<dyn FnMut(&mut Cx<'_>, &[Val]) -> Result<Vec<Val>, Trap>>;

const POST: (u64, u64) = (4, 40);
const USER: (u64, u64) = (5, 50);

/// `err(case)` at the return area, which is the import's last argument: the tag,
/// then the case where the payload starts.
fn refuse(payload: u32, case: u8) -> impl FnMut(&mut Cx<'_>, &[Val]) -> Result<Vec<Val>, Trap> {
    move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u64(rp, 0);
        cx.u64(rp + 8, 0);
        cx.u8(rp, 1);
        cx.u8(rp + payload, case);
        Ok(vec![])
    }
}

/// A run that failed as a refused host call fails: the reason was given to the
/// engine, then the run trapped, and nothing of it was committed.
fn refused(out: Result<(), Trap>, host: &Scripted, says: &str) {
    assert!(
        matches!(out, Err(Trap::Unreachable { .. })),
        "the run should fail, but: {out:?}"
    );
    let why = host.failing.last().expect("a reason was given");
    assert!(why.contains(says), "the reason `{why}` should say `{says}`");
    assert_ne!(host.journal.last(), Some(&"commit"), "{:?}", host.journal);
}

fn counter(h: &mut Scripted, name: &str) {
    h.parts.insert((POST.0, part(name)), vec![]);
    h.parts.insert(
        (POST.0, part(&format!("{name}--public"))),
        Bytes::default().int(0).done(),
    );
}

/// `entity.players` and the direct lookups: one player, whose body is [`USER`].
fn one_player(h: &mut Scripted, backend: &patina_manifold::Backend) {
    players_mocks(h, backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some(USER),
        }]
    });
}

#[test]
fn bk8_a_refused_tell_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "greeter.pta",
            "component Greeter {
    sync var greeted = 0
    on use(player: Player) {
        greeted += 1
        player.tell(\"hello\")
    }
}
",
        )],
    ));
    // The control: a host that takes the message.
    let mut h = Scripted::new();
    counter(&mut h, "greeter");
    one_player(&mut h, &backend);
    h.on("manifold:entity/messages#tell", ok);
    let mut run = Run::new(&linked, h);
    run.dispatch("Greeter", "use", POST, USER).unwrap();
    assert_eq!(run.host().asked("manifold:entity/messages#tell").len(), 1);
    assert_eq!(run.host().journal.last(), Some(&"commit"));

    // `message-error::not-permitted` is case 2.
    let mut h = Scripted::new();
    counter(&mut h, "greeter");
    one_player(&mut h, &backend);
    h.on("manifold:entity/messages#tell", refuse(4, 2));
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Greeter", "use", POST, USER);
    refused(out, run.host(), "permission");
}

#[test]
fn bk8_a_refused_sound_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "bell.pta",
            "component Bell {
    sync var rung = 0
    on use(other) {
        rung += 1
        entity.play_sound(@base:frost_cast)
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    counter(&mut h, "bell");
    // `emit-error::unknown-key` is case 0.
    h.on("manifold:audio/sound-events#emit", refuse(4, 0));
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Bell", "use", POST, USER);
    refused(out, run.host(), "unknown-key");
}

#[test]
fn bk8_a_refused_submit_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "mayfly.pta",
            "component Mayfly {
    sync var used = 0
    on use(other) {
        used += 1
        entity.despawn()
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    counter(&mut h, "mayfly");
    // The checks pass; the queue then refuses (`submit-error::queue-full`, case 3).
    h.on("manifold:entity/entity#check-ops", ok);
    h.on("manifold:entity/entity#submit", refuse(8, 3));
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Mayfly", "use", POST, USER);
    refused(out, run.host(), "queue-full");
}

#[test]
fn bk8_a_refused_cancel_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "stopper.pta",
            "component Stopper {
    sync var job: Task? = none
    on use(other) {
        if let j = job { j.cancel() }
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.parts.insert((POST.0, part("stopper")), vec![]);
    h.parts.insert(
        (POST.0, part("stopper--public")),
        // The task there: as an `Option` where a screen reads it (R9-4).
        Bytes::default().byte(1).int(31).done(),
    );
    // `task-error::unavailable` is case 1.
    h.on("manifold:core/tasks#cancel", refuse(4, 1));
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Stopper", "use", POST, USER);
    refused(out, run.host(), "unavailable");
}

const WAITER: &str = "component Waiter {
    sync var steps = 0
    fn run() {
        steps += 1
        wait 1s
        steps += 10
    }
    on use(other) {
        start run()
    }
}
";

/// How many bytes a postcard `Vec<TaskFrame>` at the start of `bytes` takes.
fn stack_len(bytes: &[u8]) -> usize {
    fn varint(bytes: &[u8], at: &mut usize) -> u64 {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = bytes[*at];
            *at += 1;
            v |= u64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return v;
            }
        }
    }
    let mut at = 0;
    let n = varint(bytes, &mut at);
    for _ in 0..n {
        for _ in 0..3 {
            varint(bytes, &mut at);
        }
        let len = varint(bytes, &mut at) as usize;
        at += len;
    }
    at
}

/// A host for the task system: one task of the waiter on [`POST`] is due, with
/// `stack` (a postcard `Vec<TaskFrame>`) and `woke` (its `WokeBy`).
fn task_host(owner: &[u8], stack: &[u8], woke: &[u8]) -> Scripted {
    let mut h = Scripted::new();
    counter(&mut h, "waiter");
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![Val::I64(1000)])
    });
    let mut due = Vec::new();
    varint(1, &mut due);
    varint(31, &mut due);
    due.extend_from_slice(owner);
    due.extend_from_slice(stack);
    due.extend_from_slice(woke);
    h.on("manifold:core/tasks#take-due", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&due);
        cx.u32(rp, at);
        cx.u32(rp + 4, due.len() as u32);
        Ok(vec![])
    });
    // `resolve-id`: ok(some(handle)).
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, POST.0);
        Ok(vec![])
    });
    h
}

/// The waiter's task as its `start` hands it to the engine: its owner and its
/// first stack.
fn started(linked: &patina_manifold::Linked) -> (Vec<u8>, Vec<u8>) {
    let spawn: Rc<RefCell<Vec<u8>>> = Rc::default();
    let into = Rc::clone(&spawn);
    let mut h = Scripted::new();
    counter(&mut h, "waiter");
    h.on("manifold:core/tasks#start", move |cx, args| {
        *into.borrow_mut() = cx.bytes(args[0], args[1]);
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 31);
        Ok(vec![])
    });
    let mut run = Run::new(linked, h);
    run.dispatch("Waiter", "use", POST, USER).unwrap();
    let spawn = spawn.borrow().clone();
    // `TaskSpawn { owner { entity, component }, stack }`.
    let mut at = 0;
    for _ in 0..2 {
        while spawn[at] & 0x80 != 0 {
            at += 1;
        }
        at += 1;
    }
    (spawn[..at].to_vec(), spawn[at..].to_vec())
}

fn run_tasks(run: &mut Run<'_>) -> Result<(), Trap> {
    run.call("patina.sys.tasks", &[Val::I32(1)]).map(|_| ())
}

/// A refused `pause` used to be ignored: the resumed stretch was committed, the
/// engine kept the old frames, and the stretch ran again every tick. The stretch
/// is undone (the engine cancels the task: E3). Since the second engine wave the
/// engine reports the refusal itself, at the refused wait, so the compiled code
/// rolls the stretch back and says nothing more: the run no longer fails (PT-2).
#[test]
fn bk8_a_refused_pause_undoes_the_stretch_it_follows() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("waiter.pta", WAITER)]));
    let (owner, stack) = started(&linked);

    // The control: the engine takes the pause, and the stretch is kept.
    let paused: Rc<RefCell<Vec<u8>>> = Rc::default();
    let into = Rc::clone(&paused);
    let mut h = task_host(&owner, &stack, &[0]);
    h.on("manifold:core/tasks#pause", move |cx, args| {
        *into.borrow_mut() = cx.bytes(args[1], args[2]);
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).unwrap();
    assert_eq!(
        run.host().parts[&(POST.0, part("waiter--public"))],
        Bytes::default().int(1).done()
    );
    assert_eq!(run.host().journal.last(), Some(&"commit"));
    assert!(!paused.borrow().is_empty());

    // `task-error::refused(string)` is case 3.
    let mut h = task_host(&owner, &stack, &[0]);
    h.on("manifold:core/tasks#pause", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 4, 3);
        cx.list_at(rp + 4, 3, 4, b"the stack is over its limit");
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).expect("the engine reports a refused pause, the run goes on");
    assert_eq!(run.host().journal, ["begin", "rollback"]);
    assert_eq!(
        run.host().parts[&(POST.0, part("waiter--public"))],
        Bytes::default().int(0).done(),
        "the stretch is undone"
    );
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
}

#[test]
fn bk8_a_refused_finish_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("waiter.pta", WAITER)]));
    let (owner, stack) = started(&linked);
    // Run it to its wait, and keep the stack it pauses with.
    let paused: Rc<RefCell<Vec<u8>>> = Rc::default();
    let into = Rc::clone(&paused);
    let mut h = task_host(&owner, &stack, &[0]);
    h.on("manifold:core/tasks#pause", move |cx, args| {
        *into.borrow_mut() = cx.bytes(args[1], args[2]);
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).unwrap();
    let pause = paused.borrow().clone();
    let stack = pause[..stack_len(&pause)].to_vec();
    // Woken by its time (`WokeBy::Time { due }`), it runs to its end.
    let mut woke = vec![1];
    varint(1040, &mut woke);

    // The control: it finishes.
    let mut h = task_host(&owner, &stack, &woke);
    h.on("manifold:core/tasks#finish", ok);
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).unwrap();
    assert_eq!(
        run.host().parts[&(POST.0, part("waiter--public"))],
        Bytes::default().int(10).done()
    );

    // `task-error::unavailable` is case 1.
    let mut h = task_host(&owner, &stack, &woke);
    h.on("manifold:core/tasks#finish", refuse(4, 1));
    let mut run = Run::new(&linked, h);
    let out = run_tasks(&mut run);
    refused(out, run.host(), "unavailable");
}

/// `emit-error::other(code)` at the return area, which is the import's last
/// argument (`other` is case 8).
fn sound_refused_as(
    code: &'static str,
) -> impl FnMut(&mut Cx<'_>, &[Val]) -> Result<Vec<Val>, Trap> {
    move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u64(rp, 0);
        cx.u64(rp + 8, 0);
        cx.u8(rp, 1);
        cx.list_at(rp + 4, 8, 4, code.as_bytes());
        Ok(vec![])
    }
}

const BELL: &str = "component Bell {
    sync var rung = 0
    on use(other) {
        rung += 1
        entity.play_sound(@base:frost_cast)
    }
}
";

/// Decided 2026-11-13: a sound the engine drops because the tick's sound budget is
/// spent (`other(\"rate-limited\")`) is not a refusal. The budget exists to drop the
/// excess, and a dropped sound must not undo what the handler did: the call
/// returns normally and nothing is reported. Any other answer still fails the run.
#[test]
fn bk8_a_rate_limited_sound_is_dropped_and_the_run_goes_on() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("bell.pta", BELL)]));

    let mut h = Scripted::new();
    counter(&mut h, "bell");
    h.on(
        "manifold:audio/sound-events#emit",
        sound_refused_as("rate-limited"),
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("Bell", "use", POST, USER)
        .expect("a dropped sound does not fail the run");
    assert_eq!(
        run.host().parts[&(POST.0, part("bell--public"))],
        Bytes::default().int(1).done(),
        "the handler's change stays"
    );
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    assert_eq!(run.host().journal.last(), Some(&"commit"));
    assert!(run.host().asked("manifold:core/diagnostics#log").is_empty());

    // Another code under the same case is a refusal like any other.
    let mut h = Scripted::new();
    counter(&mut h, "bell");
    h.on(
        "manifold:audio/sound-events#emit",
        sound_refused_as("rate-limited-forever"),
    );
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Bell", "use", POST, USER);
    refused(out, run.host(), "rate-limited-forever");
}

/// The same for a cue the server decides on inside `server { }`, which is the same
/// sound event.
#[test]
fn bk8_a_rate_limited_cue_in_a_server_block_is_dropped_too() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "caster.pta",
            "component Caster {
    sync var casts = 0
    var heard = 0
    predicted on press(@game:cast) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        casts += 1
        server {
            heard += 1
            play_cue(@base:frost_cast, at: hit.point)
        }
    }
}
",
        )],
    ));
    let host = |code: &'static str| {
        let mut h = Scripted::new();
        h.parts
            .insert((7, part("caster")), Bytes::default().int(0).done());
        h.parts
            .insert((7, part("caster--public")), Bytes::default().int(0).done());
        // `ref-of`: ok(some({ entity, id })).
        h.on("manifold:entity/entity#ref-of", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, args[0].i64() as u64);
            cx.u64(rp + 24, 70);
            Ok(vec![])
        });
        // The trace meets something at (1, 2, 3).
        h.on("manifold:entity/entity#trace", |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let mut hits = vec![1u8];
            for x in [1.0f64, 2.0, 3.0] {
                hits.extend_from_slice(&x.to_le_bytes());
            }
            for x in [0.0f32, 1.0, 0.0, 5.0] {
                hits.extend_from_slice(&x.to_le_bytes());
            }
            hits.extend_from_slice(&[0, 0, 0]);
            cx.u8(rp, 0);
            cx.list_at(rp + 4, 1, 4, &hits);
            Ok(vec![])
        });
        h.on("manifold:audio/sound-events#emit", sound_refused_as(code));
        h
    };
    let mut run = Run::new(&linked, host("rate-limited"));
    run.predicted("Caster.press@game:cast", 7, Trigger::Press)
        .expect("a dropped cue does not fail the run");
    assert_eq!(
        run.host().parts[&(7, part("caster"))],
        Bytes::default().int(1).done(),
        "the block's change stays"
    );
    assert!(run.host().failing.is_empty());

    let mut run = Run::new(&linked, host("no-such-bus"));
    let out = run.predicted("Caster.press@game:cast", 7, Trigger::Press);
    assert!(matches!(out, Err(Trap::Unreachable { .. })), "{out:?}");
    assert!(run.host().failing[0].contains("no-such-bus"));
}

// ---- the engine's reasons, second wave --------------------------------------------

/// `message-error::other(code)` at the return area, which is the import's last
/// argument (`other` is case 3).
fn message_refused_as(
    code: &'static str,
) -> impl FnMut(&mut Cx<'_>, &[Val]) -> Result<Vec<Val>, Trap> {
    move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u64(rp, 0);
        cx.u64(rp + 8, 0);
        cx.u8(rp, 1);
        cx.list_at(rp + 4, 3, 4, code.as_bytes());
        Ok(vec![])
    }
}

/// The line of `src` that holds `needle` for the `nth` time, counted from 1.
fn line_of(src: &str, needle: &str, nth: usize) -> u32 {
    src.lines()
        .enumerate()
        .filter(|(_, l)| l.contains(needle))
        .nth(nth)
        .map(|(i, _)| i as u32 + 1)
        .unwrap_or_else(|| panic!("`{needle}` is in the source"))
}

fn failed_at(out: &Result<(), Trap>) -> u32 {
    match out {
        Err(Trap::Unreachable { line }) => *line,
        other => panic!("the run should fail, but: {other:?}"),
    }
}

const GREETER: &str = "component Greeter {
    sync var greeted = 0
    on use(player: Player) {
        greeted += 1
        player.tell(\"hello\")
    }
}
";

/// What a told message's apply would refuse, the engine now refuses at the call
/// (second wave, TELL): each fails the run at the `tell`, with the engine's code.
#[test]
fn a_refused_tell_names_the_engines_reason() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("greeter.pta", GREETER)]));
    for code in ["unknown-style", "too-long", "not-a-team"] {
        let mut h = Scripted::new();
        counter(&mut h, "greeter");
        one_player(&mut h, &backend);
        h.on("manifold:entity/messages#tell", message_refused_as(code));
        let mut run = Run::new(&linked, h);
        let out = run.dispatch("Greeter", "use", POST, USER);
        assert_eq!(
            failed_at(&out),
            line_of(GREETER, "player.tell", 0),
            "{code}"
        );
        refused(out, run.host(), code);
    }
}

const CRIER: &str = "component Crier {
    sync var cried = 0
    event fired
    on use(other) {
        cried += 1
        emit fired
        emit fired
    }
}
";

/// A raise the engine refuses (an event too large, a mod over the tick's rate, a
/// name too long, an entity that is gone) fails the run at the `emit`, with the
/// engine's code; it used to say only that the event could not be raised.
#[test]
fn a_refused_raise_names_the_engines_reason() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("crier.pta", CRIER)]));
    // The control: a host that takes both events.
    let mut h = Scripted::new();
    counter(&mut h, "crier");
    h.on("manifold:entity/messages#raise", ok);
    let mut run = Run::new(&linked, h);
    run.dispatch("Crier", "use", POST, USER).unwrap();
    assert_eq!(run.host().asked("manifold:entity/messages#raise").len(), 2);

    for code in ["too-large", "rate-limited", "bad-event", "no-entity"] {
        let mut h = Scripted::new();
        counter(&mut h, "crier");
        h.on("manifold:entity/messages#raise", message_refused_as(code));
        let mut run = Run::new(&linked, h);
        let out = run.dispatch("Crier", "use", POST, USER);
        assert_eq!(failed_at(&out), line_of(CRIER, "emit fired", 0), "{code}");
        refused(out, run.host(), code);
    }
}

/// A mod over the tick's rate of raises is refused at the raise that went over,
/// not at an earlier one; and `rate-limited` is a refusal for a raise, though it
/// is none for a sound (decision D3 of the second wave).
#[test]
fn a_raise_past_the_ticks_rate_fails_at_the_raise_that_went_over() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("crier.pta", CRIER)]));
    let mut h = Scripted::new();
    counter(&mut h, "crier");
    let mut taken = 0;
    let mut over = message_refused_as("rate-limited");
    h.on("manifold:entity/messages#raise", move |cx, args| {
        taken += 1;
        if taken == 1 {
            ok(cx, args)
        } else {
            over(cx, args)
        }
    });
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Crier", "use", POST, USER);
    assert_eq!(run.host().asked("manifold:entity/messages#raise").len(), 2);
    assert_eq!(failed_at(&out), line_of(CRIER, "emit fired", 1));
    refused(out, run.host(), "rate-limited");
}

/// PT-2, the compiled code's half (second engine wave): a pause the engine refuses
/// is the engine's to report. It cancels the task and names the refused wait, so
/// the compiled code undoes the stretch it just resumed and goes on: the run does
/// not fail, nothing more is said, and the other due tasks of the call get their
/// turn. Here two tasks of one waiter are due and the engine refuses the first's
/// pause.
#[test]
fn a_refused_pause_undoes_its_stretch_and_the_run_goes_on() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("waiter.pta", WAITER)]));
    let (owner, stack) = started(&linked);

    let mut h = Scripted::new();
    counter(&mut h, "waiter");
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![Val::I64(1000)])
    });
    // Two due tasks, 31 then 32, both at their start.
    let mut due = Vec::new();
    varint(2, &mut due);
    for task in [31, 32] {
        varint(task, &mut due);
        due.extend_from_slice(&owner);
        due.extend_from_slice(&stack);
        due.push(0);
    }
    h.on("manifold:core/tasks#take-due", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&due);
        cx.u32(rp, at);
        cx.u32(rp + 4, due.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, POST.0);
        Ok(vec![])
    });
    // `task-error::refused(string)` is case 3: for task 31 only.
    h.on("manifold:core/tasks#pause", |cx, args| {
        if args[0].i64() == 31 {
            let rp = args[3].i32() as u32;
            cx.u8(rp, 1);
            cx.u8(rp + 4, 3);
            cx.list_at(rp + 4, 3, 4, b"the stack is over its limit");
            Ok(vec![])
        } else {
            ok(cx, args)
        }
    });
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).expect("a refused pause does not fail the run");
    assert_eq!(
        run.host().journal,
        ["begin", "rollback", "begin", "commit"],
        "the refused task's stretch is undone, the other's is kept"
    );
    assert_eq!(
        run.host().parts[&(POST.0, part("waiter--public"))],
        Bytes::default().int(1).done(),
        "one step: the second task's"
    );
    assert_eq!(run.host().asked("manifold:core/tasks#pause").len(), 2);
    assert!(
        run.host().failing.is_empty(),
        "the engine reports the refusal, the compiled code says nothing: {:?}",
        run.host().failing
    );
}

// ---- readings (D50): a refused reading fails the run, never reads as an answer ----

/// `players-in`, `aim-of`, `count`: their answer is `result<_, query-error>` or
/// `result<_, item-error>`, laid out where the test's [`refuse`] writes it.
fn payload_of(backend: &patina_manifold::Backend, iface: &str, func: &str) -> u32 {
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let iface = format!("manifold:{iface}@{}", backend.resolved.version);
    let ret = t.result_of(&iface, func).unwrap();
    t.result_payload(&ret).unwrap().0
}

/// D50: `world.players.count` read a refused `players-in` as no players, and the
/// run went on and committed.
#[test]
fn d50_a_refused_players_count_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "census.pta",
            "component Census {
    sync var seen = 0
    on use(other) {
        seen = world.players.count + 1
    }
}
",
        )],
    ));
    // The control: no players, counted.
    let mut h = Scripted::new();
    counter(&mut h, "census");
    h.on("manifold:entity/entity#players-in", ok);
    let mut run = Run::new(&linked, h);
    run.dispatch("Census", "use", POST, USER).unwrap();
    assert_eq!(run.host().journal.last(), Some(&"commit"));

    // `query-error::not-declared` is case 1.
    let po = payload_of(&backend, "entity/entity", "players-in");
    let mut h = Scripted::new();
    counter(&mut h, "census");
    h.on("manifold:entity/entity#players-in", refuse(po, 1));
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Census", "use", POST, USER);
    // `world.players` is the list of the world's players (FL C01; ladder-on-base 2):
    // its count reads the list, and the refused read says so.
    refused(out, run.host(), "the world's players could not be read");
    refused_how(run.host(), "did not declare");
}

/// The engine's reason follows ours.
fn refused_how(host: &Scripted, says: &str) {
    let why = host.failing.last().expect("a reason was given");
    assert!(why.contains(says), "the reason `{why}` should say `{says}`");
}

/// D50: `entity_within` read a refused `aim-of` (a negative range is `invalid`)
/// as nothing in the way.
#[test]
fn d50_a_refused_aim_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "pointer.pta",
            "component Pointer {
    sync var looked = 0
    on use(by: Player) {
        looked += 1
        let seen = by.entity_within(5m) ?? return
        looked += 1
    }
}
",
        )],
    ));
    let po = payload_of(&backend, "entity/entity", "aim-of");
    // The control: nothing in the way, and the run is kept.
    let mut h = Scripted::new();
    counter(&mut h, "pointer");
    one_player(&mut h, &backend);
    h.on("manifold:entity/entity#aim-of", ok);
    let mut run = Run::new(&linked, h);
    run.dispatch("Pointer", "use", POST, USER).unwrap();
    assert_eq!(run.host().journal.last(), Some(&"commit"));

    // `query-error::invalid(string)` is case 2.
    let mut h = Scripted::new();
    counter(&mut h, "pointer");
    one_player(&mut h, &backend);
    h.on("manifold:entity/entity#aim-of", refuse(po, 2));
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Pointer", "use", POST, USER);
    refused(out, run.host(), "the player's aim could not be read");
}

/// D50: `inventory.count` skipped a container whose `count` was refused, and
/// answered what the others held.
#[test]
fn d50_a_refused_count_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "pantry.pta",
            "component Pantry {
    sync var loaves = 0
    on use(by: Player) {
        loaves = by.inventory.count(@base:bread) + 1
    }
}
",
        )],
    ));
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let containers = format!("manifold:item/containers@{}", backend.resolved.version);
    let list = t.result_of(&containers, "containers-of").unwrap();
    let csize = t.layouts.size(&t.list_element(&list).unwrap()) as usize;
    let po = payload_of(&backend, "item/containers", "count");
    let host = |count: HostFn| {
        let mut h = Scripted::new();
        counter(&mut h, "pantry");
        one_player(&mut h, &backend);
        // One container, on the body (case 0, `entity`).
        h.on("manifold:item/containers#containers-of", move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let at = cx.alloc(&vec![0u8; csize]);
            cx.u32(rp, at);
            cx.u32(rp + 4, 1);
            Ok(vec![])
        });
        h.on("manifold:item/containers#count", count);
        h
    };
    // The control: nothing held, counted.
    let mut run = Run::new(&linked, host(Box::new(ok)));
    run.dispatch("Pantry", "use", POST, USER).unwrap();
    assert_eq!(run.host().journal.last(), Some(&"commit"));

    // `item-error`'s first case.
    let mut run = Run::new(&linked, host(Box::new(refuse(po, 0))));
    let out = run.dispatch("Pantry", "use", POST, USER);
    refused(
        out,
        run.host(),
        "what the entity carries could not be counted",
    );
}

/// D50: the world's carrier's lasting id was read from `ref-of`'s answer with
/// neither its error nor its option looked at.
#[test]
fn d50_a_refused_or_missing_carrier_id_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "beacon.pta",
            "component Beacon {
    sync var lit = 0
    on use(other) {
        let here = world.carrier
        lit += 1
    }
}
",
        )],
    ));
    const CARRIER: u64 = 77;
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let spaces = format!("manifold:world/world-spaces@{v}");
    let (cpo, _) = t
        .option_payload(&t.result_of(&spaces, "scope-carrier").unwrap())
        .unwrap();
    let po = payload_of(&backend, "entity/entity", "ref-of");
    let host = |ref_of: HostFn| {
        let mut h = Scripted::new();
        counter(&mut h, "beacon");
        h.on(
            "manifold:world/world-spaces#scope-carrier",
            move |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                cx.u8(rp, 1);
                cx.u64(rp + cpo, CARRIER);
                Ok(vec![])
            },
        );
        h.on("manifold:entity/entity#ref-of", ref_of);
        h
    };
    // `query-error::not-declared` is case 1.
    let mut run = Run::new(&linked, host(Box::new(refuse(po, 1))));
    let out = run.dispatch("Beacon", "use", POST, USER);
    refused(
        out,
        run.host(),
        "the carrier's lasting id could not be read",
    );
    // `ok(none)`: the carrier it was just handed is gone.
    let mut run = Run::new(&linked, host(Box::new(ok)));
    let out = run.dispatch("Beacon", "use", POST, USER);
    refused(out, run.host(), "carrier is gone");
}

/// The functions `f` calls, at any depth of its body.
fn callees(f: &patina_ir::Function) -> Vec<String> {
    fn walk(body: &[patina_ir::Inst], out: &mut Vec<String>) {
        for i in body {
            match i {
                patina_ir::Inst::Call {
                    callee: patina_ir::Callee::Func(name),
                    ..
                } => out.push(name.clone()),
                patina_ir::Inst::Block(b) | patina_ir::Inst::Loop(b) => walk(b, out),
                patina_ir::Inst::If {
                    then, otherwise, ..
                } => {
                    walk(then, out);
                    walk(otherwise, out);
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&f.body, &mut out);
    out
}

/// D61: a run that needed more memory than a run may have ended in a bare trap in
/// a mod with no map; and in one with maps, the words came from inside
/// `cabi_realloc`, which the host calls inside a call of its own.
#[test]
fn d61_an_allocation_that_fails_says_why_and_the_hosts_never_calls_back() {
    use patina_ir::runtime::{ALLOC, ALLOC_BARE, REALLOC};
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "tally.pta",
            "component Tally {
    sync var n = 0
    on use(other) {
        n += 1
    }
}
",
        )],
    ));
    let f = |name: &str| {
        linked
            .pir
            .functions
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let fail = patina_manifold::glue_ext::FAIL_HERE;
    assert!(
        callees(f(ALLOC)).iter().any(|c| c == fail),
        "{:?}",
        callees(f(ALLOC))
    );
    assert_eq!(callees(f(REALLOC)), [ALLOC_BARE]);
    assert!(!callees(f(ALLOC_BARE)).iter().any(|c| c == fail));
    let words = patina_manifold::OUT_OF_MEMORY_PLAIN.as_bytes();
    assert!(
        linked
            .pir
            .data
            .iter()
            .any(|d| d.windows(words.len()).any(|w| w == words)),
        "the words are in the module"
    );
}
