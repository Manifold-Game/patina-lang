//! A run a player caused is checked as that player [B6; r7/run-actor]: a request's
//! run edits as its sender, a use's as its user, and a call either starts keeps the
//! player at its stack's bottom (`patina_manifold::tasks::PLAYER_FRAME`), so its edits
//! act as them when it goes on, found again by their durable id (no connection for
//! one who has left). A call nobody's run started edits as the mod. Compiled against
//! Manifold's real host bundle and run on the scripted host. Fails without an engine.

mod review_backend_support;

use patina_manifold::ManifoldLinked;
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
    dive_of(backend, &diver(depth))
}

/// [`dive`] of a `Diver` written as `src`.
fn dive_of(backend: &std::sync::Arc<patina_manifold::Backend>, src: &str) -> (usize, Vec<String>) {
    let linked = linked(build(backend, &[("diver.pta", src)]));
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

/// `Diver` again, but nothing it does edits, and the one call it makes on another
/// entity is of its own mod's `Pinger`, which runs inside its run: it calls no other
/// mod (`tests/mods/patina-probes`' `deep.pta` beside its `duel.pta`).
fn own_caller(depth: u32) -> String {
    format!(
        "component Pinger {{
    sync var pings = 0

    pub fn ping() {{
        pings += 1
    }}
}}

component Diver {{
    sync var stage = 0

    on use(player: Player) {{
        start dive({depth})
    }}

    fn poke(other: Entity with Pinger) {{
        other.Pinger.ping()
    }}

    fn dive(n: int) {{
        if n > 0 {{
            dive(n - 1)
            return
        }}
        stage = 2
        wait 1s
        stage = 3
    }}
}}
"
    )
}

/// The cause of round 8's `probes_server::a_call_that_waits_nested_too_deep_fails_at_the_call`:
/// a call of the mod's own component on another entity was taken for a call into
/// another mod, so a mod that calls none kept the run's player at its tasks' bottom,
/// and its calls that wait could nest one frame less than the engine's 32 [Q34, B6].
#[test]
fn a_mod_that_calls_only_its_own_components_keeps_no_player_and_all_32_frames() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("diver.pta", &own_caller(31))]));
    let text: String = linked
        .pir
        .functions
        .iter()
        .map(patina_ir::print::function)
        .collect();
    assert!(
        text.contains("patina.remote.Pinger.ping"),
        "the diver calls its own Pinger on another entity"
    );
    assert!(
        linked.pir.function(patina_manifold::carry::CARRY).is_none(),
        "nothing to carry"
    );
    assert!(!text.contains("carry-player"), "no player carried");
    assert!(
        !linked.manifold().player_frame,
        "no player kept at a task's bottom"
    );
    // 31 deep is 32 frames of calls, all the engine's.
    let (kept, failing) = dive_of(&backend, &own_caller(31));
    assert_eq!(kept, 32, "{failing:#?}");
    assert!(failing.is_empty(), "{failing:#?}");
    // 32 deep would be 33: refused at the call, in the words of a mod that keeps no
    // player.
    let (kept, failing) = dive_of(&backend, &own_caller(32));
    assert_eq!(kept, 0, "not paused");
    assert!(
        failing
            .iter()
            .any(|f| f.contains("nested too deep (at most 32)")),
        "{failing:#?}"
    );
}

// ---- the owner's Q33 to Q36 (2026-12-05) ------------------------------------------

/// A mason whose touch, gift and plain press each edit, and a `pub fn` another mod
/// calls that edits.
const HANDS: &str = "pub component Mason {
    sync var count = 0

    on touch(other: Player) {
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        count = 1
    }

    on given {
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        count = 2
    }

    on press(@game:cast) {
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        count = 3
    }

    pub fn place() {
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        count = 4
    }
}
";

#[test]
fn q35_a_touchs_edit_acts_as_the_player_who_touched() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mason.pta", HANDS)]));
    let (h, actors) = host(&backend, Some(9));
    let mut run = Run::new(&linked, h);
    run.dispatch("Mason", "touch", POST, USER).expect("runs");
    assert_eq!(count(&mut run), Bytes::default().int(1).done());
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 9, ID.0 as i64, ID.1 as i64)],
        "as the player who touched, not the mod"
    );
}

#[test]
fn q35_a_gifts_edit_acts_as_the_player_who_gave() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mason.pta", HANDS)]));
    let (mut h, actors) = host(&backend, Some(9));
    // The stack lifted from where the gift is: whatever it holds, the edit's actor
    // is what is read.
    h.on("manifold:item/items#lift", ok);
    h.on("manifold:item/inventory#lift", ok);
    let mut run = Run::new(&linked, h);
    let out = run.call(
        "patina.dispatch.Mason.given",
        &[
            Val::I32(1),
            Val::I64(POST.0 as i64),
            Val::I64(POST.1 as i64),
            Val::I64(USER.0 as i64),
            Val::I64(USER.1 as i64),
            Val::I32(0),
            Val::I32(0),
            Val::I32(1),
            Val::I32(0),
            Val::I32(0),
            Val::I32(0),
        ],
    );
    let failing = run.host().failing.clone();
    let asked: Vec<String> = run.host().log.iter().map(|a| a.name.clone()).collect();
    out.unwrap_or_else(|e| panic!("{e:?}; {failing:#?}; {asked:#?}"));
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 9, ID.0 as i64, ID.1 as i64)],
        "as the player who gave, not the mod"
    );
}

#[test]
fn q35_a_plain_presss_edit_acts_as_the_presser() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mason.pta", HANDS)]));
    // The relay's event is raised on the presser's body: its handler's run is theirs.
    let relay = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.clone())
        .find(|n| n.starts_with("patina.dispatch.Mason.on.") && n.contains(".press."))
        .expect("the press's relay is heard");
    let (mut h, actors) = host(&backend, Some(9));
    h.parts.insert((USER.0, part("mason")), vec![]);
    h.parts.insert(
        (USER.0, part("mason--public")),
        Bytes::default().int(0).done(),
    );
    let mut run = Run::new(&linked, h);
    run.call(
        &relay,
        &[
            Val::I32(1),
            Val::I64(USER.0 as i64),
            Val::I64(USER.1 as i64),
            Val::I64(USER.0 as i64),
            Val::I64(USER.1 as i64),
        ],
    )
    .expect("runs");
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 9, ID.0 as i64, ID.1 as i64)],
        "as the player who pressed, not the mod"
    );
}

/// The engine's `plugin-calls#call` of `game::Mason.place` on [`POST`], another
/// mod's call, with `run-player` answering `carried`.
fn called(backend: &std::sync::Arc<patina_manifold::Backend>, carried: Option<u64>) -> Vec<Actor> {
    let linked = linked(build(backend, &[("mason.pta", HANDS)]));
    let (mut h, actors) = host(backend, Some(9));
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let iface = format!("manifold:interop/calls@{}", backend.resolved.version);
    let ret = t.result_of(&iface, "run-player").unwrap();
    let (po, pref) = t.option_payload(&ret).unwrap();
    let (peer_off, _) = t.field(&pref, "peer").unwrap();
    let (id_off, pid) = t.field(&pref, "id").unwrap();
    let (hi_off, _) = t.field(&pid, "high").unwrap();
    let (lo_off, _) = t.field(&pid, "low").unwrap();
    h.on("manifold:interop/calls#run-player", move |cx, args| {
        let rp = args[0].i32() as u32;
        cx.u8(rp, u8::from(carried.is_some()));
        if let Some(peer) = carried {
            cx.u64(rp + po + peer_off, peer);
            cx.u64(rp + po + id_off + hi_off, ID.0);
            cx.u64(rp + po + id_off + lo_off, ID.1);
        }
        Ok(vec![])
    });
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, POST.1);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let rp = run
        .call(
            "patina.export.call",
            &[
                Val::I32(1),
                // caller: its module's name and how deep the call is.
                Val::I32(0),
                Val::I32(0),
                Val::I32(1),
                // target: component(entity, component type).
                Val::I32(1),
                Val::I64(POST.0 as i64),
                Val::I64(patina_manifold::decls::type_id("game:mason") as i64),
                Val::I64(patina_manifold::decls::type_id("game::Mason.place") as i64),
                Val::I32(0),
                Val::I32(0),
            ],
        )
        .expect("runs")[0]
        .i32() as u32;
    assert_eq!(run.m.mem.read(rp, 1).unwrap()[0], 0, "returned");
    assert_eq!(count(&mut run), Bytes::default().int(4).done());
    actors.borrow().clone()
}

#[test]
fn q34_a_function_another_mod_calls_edits_as_the_player_the_call_carries() {
    let Some(backend) = backend() else { return };
    assert_eq!(
        called(&backend, Some(9)),
        [(0, 9, ID.0 as i64, ID.1 as i64)],
        "as the caller's player, under the callee's own permissions"
    );
    assert_eq!(
        called(&backend, None)[0].0,
        1,
        "a call no player's run made edits as the callee mod"
    );
    // Q33: the carried player has left (no connection): asked as them, which the
    // engine refuses, never as the mod.
    assert_eq!(
        called(&backend, Some(0)),
        [(0, 0, ID.0 as i64, ID.1 as i64)]
    );
}

#[test]
fn q34_a_call_into_another_mod_carries_the_run_player_before_it() {
    let Some(backend) = backend() else { return };
    let mut db = patina_db::Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file(
        "scripts/belts.pta",
        "pub component Ledger {
    var n = 0
    pub fn bump() {
        n += 1
    }
}
"
        .to_string(),
    );
    let b = db.build("belts", &Default::default());
    assert!(
        b.diagnostics.iter().all(|d| !d.is_error()),
        "{:#?}",
        b.diagnostics
    );
    let belts = db.interface("belts");
    let mut db = patina_db::Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file(
        "scripts/clerk.pta",
        "component Clerk {
    needs ledger: Ledger
    on use(by: Player) {
        ledger.bump()
    }
}
"
        .to_string(),
    );
    db.set_interfaces(vec![belts]);
    let linked = linked(db.build(MOD, &Default::default()));
    // Every call of `calls` that enters another mod is given the carry just
    // before it; the carry hands the engine the run's player when it has one.
    let carry = patina_manifold::carry::CARRY;
    let mut calls = 0;
    for f in &linked.pir.functions {
        let text = patina_ir::print::function(f);
        let lines: Vec<&str> = text.lines().collect();
        for (k, line) in lines.iter().enumerate() {
            if line.contains("manifold:interop/calls@") && line.contains("#call") {
                calls += 1;
                assert!(
                    k > 0 && lines[k - 1].contains(carry),
                    "{} calls another mod without its player:\n{text}",
                    f.name
                );
            }
        }
    }
    assert!(calls > 0, "the clerk calls the ledger through the engine");
    let text = patina_ir::print::function(linked.pir.function(carry).expect("the carry"));
    assert!(text.contains("carry-player"), "{text}");
}

/// The mason of [`MASON`] in a release that dropped its edits: its use still starts
/// `later`, which waits, and nothing it does edits.
const MASON_NO_EDITS: &str = "component Mason {
    sync var count = 0

    fn later() {
        wait 1s
        count += 10
        wait 1s
        count += 100
    }

    on use(player: Player) {
        start later()
    }
}
";

#[test]
fn q36_a_release_that_drops_its_edits_keeps_declaring_the_player_frame() {
    let Some(backend) = backend() else { return };
    // A release with edits declares the player's frame, and its publish records it.
    let mut db = patina_db::Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/mason.pta", MASON.to_string());
    let first = db.build(MOD, &Default::default());
    let recorded = first.ledger.clone();
    let first = linked(first);
    assert!(first.manifold().player_frame);
    let row = patina_manifold::tasks::PLAYER_FRAME_ROW;
    assert!(recorded.newest(row).is_some(), "the publish records it");

    // The next release dropped its edits. Built with no release before it, it
    // declares no frame of a player; after the first release, it keeps it.
    let fresh = linked(build(&backend, &[("mason.pta", MASON_NO_EDITS)]));
    assert!(
        !fresh.manifold().player_frame,
        "no release before: nothing kept"
    );
    let mut db = patina_db::Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/mason.pta", MASON_NO_EDITS.to_string());
    let later = db.build(MOD, &recorded);
    assert!(later.ledger.newest(row).is_some(), "and still records it");
    let later = linked(later);
    assert!(
        later.manifold().player_frame,
        "a later release keeps declaring it"
    );
    let again = patina_ir::lower::task_rt::PLAYER_AGAIN;
    assert!(
        later
            .pir
            .functions
            .iter()
            .any(|f| patina_ir::print::function(f).contains(again)),
        "the frame is read again"
    );

    // A task the first release paused, the player at its bottom, goes on in the
    // later one: the frame is read off, and the call runs.
    let (mut h, _) = host(&backend, Some(9));
    let spawn = capture_start(&mut h);
    let mut run = Run::new(&first, h);
    run.dispatch("Mason", "use", POST, USER).expect("runs");
    let (owner, stack) = split_spawn(&spawn.borrow());
    let (got, _) = frames(&stack, 0);
    assert_eq!(got[0], player_frame());
    let (mut h, _) = host(&backend, Some(9));
    due(&mut h, &owner, &stack, &[0]);
    let paused = capture_pause(&mut h);
    let mut run = Run::new(&first, h);
    run_tasks(&mut run).expect("runs");
    let pause = paused.borrow().clone();
    let (_, end) = frames(&pause, 0);
    let mut woke = vec![1];
    woke.extend([0xD0, 0x07]);
    let (mut h, _) = host(&backend, Some(9));
    due(&mut h, &owner, &pause[..end], &woke);
    let paused = capture_pause(&mut h);
    let mut run = Run::new(&later, h);
    run_tasks(&mut run).expect("the later release runs the task");
    assert_eq!(count(&mut run), Bytes::default().int(10).done());
    let (kept, _) = frames(&paused.borrow(), 0);
    assert_eq!(kept[0], player_frame(), "and keeps the player again");
}

const PRESSER: &str = "component Presser {
    sync var shown = 0
    var n = 0

    predicted on press(@game:grapple) {
        server {
            world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
            n += 1
        }
    }
}
";

#[test]
fn q35_a_predicted_presss_server_edit_acts_as_the_presser() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("presser.pta", PRESSER)]));
    let (mut h, actors) = host(&backend, Some(9));
    h.parts
        .insert((USER.0, part("presser")), Bytes::default().int(0).done());
    h.parts.insert(
        (USER.0, part("presser--public")),
        Bytes::default().int(0).done(),
    );
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, USER.1);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.predicted("Presser.press@game:grapple", USER.0, Trigger::Press)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 9, ID.0 as i64, ID.1 as i64)],
        "as the player who pressed, not the mod"
    );
}
