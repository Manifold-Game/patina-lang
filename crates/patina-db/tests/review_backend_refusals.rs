//! Host refusals (review finding BK8): a host call that answers with an error
//! fails the run at the line, with the reason; it used to be ignored for `tell`,
//! sounds, entity ops, and a task's `cancel`, `pause` and `finish`. Each is run
//! against a scripted host that refuses. Skipped when no engine is linked.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::{Cx, Scripted};
use patina_interp::{Trap, Val};
use review_backend_support::*;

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

/// `entity.players`: one player, whose body is [`USER`].
fn one_player(h: &mut Scripted) {
    h.on("manifold:entity/entity#players", |cx, args| {
        let rp = args[0].i32() as u32;
        // player-entry { player: { peer, id: { high, low } }, body: option<{ entity, id }> }
        let mut entry = Vec::new();
        for v in [9u64, 1, 2] {
            entry.extend_from_slice(&v.to_le_bytes());
        }
        entry.extend_from_slice(&1u64.to_le_bytes());
        entry.extend_from_slice(&USER.0.to_le_bytes());
        entry.extend_from_slice(&USER.1.to_le_bytes());
        let at = cx.alloc(&entry);
        cx.u8(rp, 0);
        cx.u32(rp + 4, at);
        cx.u32(rp + 8, 1);
        Ok(vec![])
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
    one_player(&mut h);
    h.on("manifold:entity/messages#tell", ok);
    let mut run = Run::new(&linked, h);
    run.dispatch("Greeter", "use", POST, USER).unwrap();
    assert_eq!(run.host().asked("manifold:entity/messages#tell").len(), 1);
    assert_eq!(run.host().journal.last(), Some(&"commit"));

    // `message-error::not-permitted` is case 2.
    let mut h = Scripted::new();
    counter(&mut h, "greeter");
    one_player(&mut h);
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
        Bytes::default().int(31).done(),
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
/// engine kept the old frames, and the stretch ran again every tick. The run that
/// resumed the task now fails, so the stretch is undone (the engine cancels the
/// task: E3).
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
    let out = run_tasks(&mut run);
    refused(out, run.host(), "pause");
    assert!(
        run.host().failing[0].contains("the stack is over its limit"),
        "{:?}",
        run.host().failing
    );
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
