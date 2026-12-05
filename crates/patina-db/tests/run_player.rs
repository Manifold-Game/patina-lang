//! A run a player caused is checked as that player [B6; r7/run-actor]: a request's
//! run edits as its sender, a use's as its user, and a call either starts keeps the
//! player at its stack's bottom (`patina_manifold::tasks::PLAYER_FRAME`), so its edits
//! act as them when it goes on, found again by their durable id (no connection for
//! one who has left). A call nobody's run started edits as the mod. Compiled against
//! Manifold's real host bundle and run on the scripted host. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use patina_interp::{Trap, Val};
use patina_manifold::tasks::{player_frame_fn, player_frame_layout, player_frame_site};
use review_backend_support::*;

const MASON: &str = "component Mason {
    sync var count = 0

    on request place(player: Player) {
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        count = 1
    }

    fn later() {
        wait 1s
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        count += 10
        wait 1s
        count += 100
    }

    on use(player: Player) {
        start later()
    }

    on request begin(player: Player) {
        start later()
    }
}
";

const POST: (u64, u64) = (4, 40);
const USER: (u64, u64) = (5, 50);
/// The test's player: durable id (1, 2), body [`USER`].
const ID: (u64, u64) = (0x0101, 0x0202);

/// Where a test puts a request's value bytes for the guest.
const VALUES: u32 = 3 << 20;

/// A `world-edit.set-block` actor as the call gave it: the case (0 a player, 1 the
/// mod), then the player's connection and durable id.
type Actor = (i32, i64, i64, i64);

/// The mason's parts, a stone the engine knows, and every `set-block` accepted, its
/// actor kept.
fn host(
    backend: &patina_manifold::Backend,
    peer: Option<u64>,
) -> (Scripted, Rc<RefCell<Vec<Actor>>>) {
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert((POST.0, part("mason")), vec![]);
    h.parts.insert(
        (POST.0, part("mason--public")),
        Bytes::default().int(0).done(),
    );
    players_mocks(&mut h, backend, move || {
        peer.map(|peer| Connected {
            peer,
            high: ID.0,
            low: ID.1,
            body: Some(USER),
        })
        .into_iter()
        .collect()
    });
    h.on("manifold:entity/entity#asset-id", |cx, args| {
        let rp = args[4].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 4, 1);
        cx.u32(rp + 8, 7);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#default-value", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 700);
        Ok(vec![])
    });
    let actors: Rc<RefCell<Vec<Actor>>> = Rc::default();
    let seen = Rc::clone(&actors);
    h.on("manifold:world/world-edit#set-block", move |cx, args| {
        seen.borrow_mut()
            .push((args[0].i32(), args[1].i64(), args[2].i64(), args[3].i64()));
        cx.u8(args[args.len() - 1].i32() as u32, 0);
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![Val::I64(1000)])
    });
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, POST.0);
        Ok(vec![])
    });
    (h, actors)
}

fn count(run: &mut Run<'_>) -> Vec<u8> {
    run.host().parts[&(POST.0, part("mason--public"))].clone()
}

/// The request `name` (no values) from the player at `peer`.
fn request(run: &mut Run<'_>, name: &str, peer: u64) -> Result<(), Trap> {
    run.m.mem.ensure(VALUES + 8);
    run.call(
        &format!("patina.request.Mason.{name}"),
        &[
            Val::I32(1),
            Val::I64(POST.0 as i64),
            Val::I64(POST.1 as i64),
            Val::I64(peer as i64),
            Val::I64(ID.0 as i64),
            Val::I64(ID.1 as i64),
            Val::I32(VALUES as i32),
            Val::I32(0),
            Val::I32(0),
        ],
    )?;
    run.call("patina.rt.post", &[Val::I32(0)]).map(|_| ())
}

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

/// A task frame: its function, site, layout and locals.
type Frame = (u32, u32, u64, Vec<u8>);

/// A postcard `Vec<TaskFrame>` at `at`: each frame's function, site, layout and
/// locals; and where it ends.
fn frames(bytes: &[u8], mut at: usize) -> (Vec<Frame>, usize) {
    let n = varint(bytes, &mut at);
    let mut out = Vec::new();
    for _ in 0..n {
        let f = varint(bytes, &mut at) as u32;
        let s = varint(bytes, &mut at) as u32;
        let lay = varint(bytes, &mut at);
        let len = varint(bytes, &mut at) as usize;
        out.push((f, s, lay, bytes[at..at + len].to_vec()));
        at += len;
    }
    (out, at)
}

/// The player frame keeping [`ID`].
fn player_frame() -> Frame {
    let mut id = ID.0.to_le_bytes().to_vec();
    id.extend(ID.1.to_le_bytes());
    (
        player_frame_fn(),
        player_frame_site(),
        player_frame_layout(),
        id,
    )
}

/// The `TaskSpawn` a run hands the engine, captured: its owner's bytes and its
/// stack's.
fn capture_start(h: &mut Scripted) -> Rc<RefCell<Vec<u8>>> {
    let spawn: Rc<RefCell<Vec<u8>>> = Rc::default();
    let into = Rc::clone(&spawn);
    h.on("manifold:core/tasks#start", move |cx, args| {
        *into.borrow_mut() = cx.bytes(args[0], args[1]);
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 31);
        Ok(vec![])
    });
    spawn
}

/// `TaskSpawn { owner { entity, component }, stack }`: the owner's bytes, the stack's.
fn split_spawn(spawn: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut at = 0;
    varint(spawn, &mut at);
    varint(spawn, &mut at);
    (spawn[..at].to_vec(), spawn[at..].to_vec())
}

/// The task system with one task of the mason due: `owner` and `stack` as its start
/// gave them, woken as it first is (`WokeBy::Started`, case 0) or by its time
/// (`WokeBy::Time`, case 1).
fn due(h: &mut Scripted, owner: &[u8], stack: &[u8], woke: &[u8]) {
    let mut due = vec![1, 31];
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
}

fn capture_pause(h: &mut Scripted) -> Rc<RefCell<Vec<u8>>> {
    let paused: Rc<RefCell<Vec<u8>>> = Rc::default();
    let into = Rc::clone(&paused);
    h.on("manifold:core/tasks#pause", move |cx, args| {
        *into.borrow_mut() = cx.bytes(args[1], args[2]);
        ok(cx, args)
    });
    paused
}

fn run_tasks(run: &mut Run<'_>) -> Result<(), Trap> {
    run.call("patina.sys.tasks", &[Val::I32(1)]).map(|_| ())
}

#[test]
fn a_requests_edit_acts_as_its_sender() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mason.pta", MASON)]));
    let (h, actors) = host(&backend, Some(9));
    let mut run = Run::new(&linked, h);
    request(&mut run, "place", 9).expect("runs");
    assert_eq!(count(&mut run), Bytes::default().int(1).done());
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 9, ID.0 as i64, ID.1 as i64)],
        "as the player who asked, not the mod"
    );
}

#[test]
fn a_call_a_use_starts_keeps_its_player_and_edits_as_them_found_again() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mason.pta", MASON)]));
    // Used by the player at connection 9: the started call's stack keeps them at its
    // bottom, under the call's own start.
    let (mut h, _) = host(&backend, Some(9));
    let spawn = capture_start(&mut h);
    let mut run = Run::new(&linked, h);
    run.dispatch("Mason", "use", POST, USER).expect("runs");
    let (owner, stack) = split_spawn(&spawn.borrow());
    let (got, _) = frames(&stack, 0);
    assert_eq!(got.len(), 2, "{got:#?}");
    assert_eq!(got[0], player_frame(), "the player, by their durable id");
    assert_eq!(
        got[1].0,
        patina_ir::suspend::function_id("Mason.later"),
        "then the call"
    );

    // Its first stretch waits; it pauses keeping the player at the bottom.
    let (mut h, actors) = host(&backend, Some(9));
    due(&mut h, &owner, &stack, &[0]);
    let paused = capture_pause(&mut h);
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).expect("runs");
    assert!(actors.borrow().is_empty());
    let pause = paused.borrow().clone();
    let (kept, end) = frames(&pause, 0);
    assert_eq!(kept.len(), 2, "{kept:#?}");
    assert_eq!(kept[0], player_frame(), "kept across the pause");
    let stack = pause[..end].to_vec();

    // The player came back on connection 12: the call's edit acts as them, by the
    // connection they are on now.
    let mut woke = vec![1];
    woke.extend([0xD0, 0x07]);
    let (mut h, actors) = host(&backend, Some(12));
    due(&mut h, &owner, &stack, &woke);
    let paused = capture_pause(&mut h);
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).expect("runs");
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 12, ID.0 as i64, ID.1 as i64)],
        "as the player whose use started it"
    );
    assert_eq!(count(&mut run), Bytes::default().int(10).done());
    let (kept, _) = frames(&paused.borrow(), 0);
    assert_eq!(kept[0], player_frame(), "and kept again");

    // The player has left: asked as them by no connection, which the engine
    // refuses, never as the mod.
    let (mut h, actors) = host(&backend, None);
    due(&mut h, &owner, &stack, &woke);
    capture_pause(&mut h);
    let mut run = Run::new(&linked, h);
    let _ = run_tasks(&mut run);
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 0, ID.0 as i64, ID.1 as i64)],
        "still as them"
    );
}

#[test]
fn a_call_a_request_starts_keeps_its_sender_and_one_that_keeps_nobody_acts_as_the_mod() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mason.pta", MASON)]));
    let (mut h, _) = host(&backend, Some(9));
    let spawn = capture_start(&mut h);
    let mut run = Run::new(&linked, h);
    request(&mut run, "begin", 9).expect("runs");
    let (owner, stack) = split_spawn(&spawn.borrow());
    let (got, _) = frames(&stack, 0);
    assert_eq!(got.len(), 2, "{got:#?}");
    assert_eq!(got[0], player_frame(), "the sender, by their durable id");

    // The same call keeping nobody (as one a timer's run started): past its first
    // wait, its edit acts as the mod, and its pause keeps nobody.
    let (_, end) = frames(&stack, 0);
    let mut alone = vec![1];
    let mut at = 1;
    // Skip the player frame: its four varints and its 16 bytes.
    for _ in 0..4 {
        varint(&stack, &mut at);
    }
    at += 16;
    alone.extend_from_slice(&stack[at..end]);
    let (mut h, _) = host(&backend, Some(9));
    due(&mut h, &owner, &alone, &[0]);
    let paused = capture_pause(&mut h);
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).expect("runs");
    let pause = paused.borrow().clone();
    let (kept, end) = frames(&pause, 0);
    assert_eq!(kept.len(), 1, "nobody kept: {kept:#?}");
    let mut woke = vec![1];
    woke.extend([0xD0, 0x07]);
    let (mut h, actors) = host(&backend, Some(9));
    due(&mut h, &owner, &pause[..end], &woke);
    capture_pause(&mut h);
    let mut run = Run::new(&linked, h);
    run_tasks(&mut run).expect("runs");
    assert_eq!(actors.borrow().len(), 1);
    assert_eq!(actors.borrow()[0].0, 1, "as the mod");
}

/// `Diver`: a use starts `dive(depth)`, which calls itself `depth` deep and waits at
/// the bottom; the component edits, so its tasks keep their player.
fn diver(depth: u32) -> String {
    format!(
        "component Diver {{
    sync var stage = 0

    on use(player: Player) {{
        start dive({depth})
    }}

    fn dive(n: int) {{
        if n > 0 {{
            dive(n - 1)
            return
        }}
        stage = 2
        wait 1s
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        stage = 3
    }}
}}
"
    )
}

/// The diver's task, started by a use and run to its wait: the stack it paused
/// with (empty when it did not), and the reasons the run failed for.
fn dive(backend: &std::sync::Arc<patina_manifold::Backend>, depth: u32) -> (usize, Vec<String>) {
    let src = diver(depth);
    let linked = linked(build(backend, &[("diver.pta", &src)]));
    let parts = |h: &mut Scripted| {
        h.parts.insert((POST.0, part("diver")), vec![]);
        h.parts.insert(
            (POST.0, part("diver--public")),
            Bytes::default().int(0).done(),
        );
    };
    let (mut h, _) = host(backend, Some(9));
    parts(&mut h);
    let spawn = capture_start(&mut h);
    let mut run = Run::new(&linked, h);
    run.dispatch("Diver", "use", POST, USER).expect("runs");
    let (owner, stack) = split_spawn(&spawn.borrow());
    let (mut h, _) = host(backend, Some(9));
    parts(&mut h);
    due(&mut h, &owner, &stack, &[0]);
    let paused = capture_pause(&mut h);
    let mut run = Run::new(&linked, h);
    let _ = run_tasks(&mut run);
    let kept = match paused.borrow().is_empty() {
        true => 0,
        false => frames(&paused.borrow(), 0).0.len(),
    };
    (kept, run.host().failing.clone())
}

#[test]
fn a_players_task_keeps_them_as_one_of_the_engines_32_frames() {
    let Some(backend) = backend() else { return };
    // 30 deep is 31 frames of calls, and the player's: 32, which the engine keeps.
    let (kept, failing) = dive(&backend, 30);
    assert_eq!(kept, 32, "{failing:#?}");
    assert!(failing.is_empty(), "{failing:#?}");
    // 31 deep would be 33: refused at the call, in words that say why.
    let (kept, failing) = dive(&backend, 31);
    assert_eq!(kept, 0, "not paused");
    assert!(
        failing
            .iter()
            .any(|f| f.contains("at most 32, or 31 in a run a player caused")),
        "{failing:#?}"
    );
}
