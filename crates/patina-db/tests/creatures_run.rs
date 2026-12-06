//! Rung 12, stage 4: a creature's hooks run in the interpreter [H2 to H7]. Each
//! shape's entry (a score, a condition, a target, a task's start, resume and stop),
//! a task paused with its frames and its wake, resumed early and when due, stopped
//! at its wait with its `defer`s run, and the example's magpie: it steals, hides its
//! treasure, gives up at a full nest, stops at its wait, and takes a gift. The
//! engine's side is a scripted creature ([`Creature`]); the engine's checkout gives
//! only its host description's tables: where a brain file may name script code,
//! and the fail codes.

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::creature::{Creature, Drop};
use patina_interp::front::{Compiled, render};
use patina_interp::world::{ENTITY_ID, Given, HANDLE, PLAYER, Target, TaskStep, World};
use patina_sema::Assets;

#[path = "review_driver_support/engine.rs"]
mod engine;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// `src` checked and lowered against the example corpus's catalog and the brain
/// files `data` (name, text), with the host's places and fail codes.
fn compile(src: &str, data: &[(&str, &str)]) -> Option<Compiled> {
    let backend = engine::backend()?;
    let mut assets = Assets::parse(&read("examples/assets.txt"));
    for (file, text) in data {
        assets.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut assets);
    let checked = front(&backend).check_with(src, &assets);
    match checked.compiled {
        Some(c) => Some(c),
        None => panic!(
            "the script has errors:\n{}",
            render(src, &checked.diagnostics)
        ),
    }
}

/// The qualified name of the body of `component` whose name ends `name`.
fn body(c: &Compiled, name: &str) -> String {
    c.bodies
        .iter()
        .map(|b| b.qualified.clone())
        .find(|q| q.ends_with(name))
        .unwrap_or_else(|| panic!("no `{name}`"))
}

/// The `Fail` code of case `name` [H4].
fn fail(c: &Compiled, name: &str) -> u16 {
    let e = c
        .prelude
        .enums
        .iter()
        .find(|e| e.name == "Fail")
        .expect("the prelude's `Fail`");
    e.cases.iter().position(|x| x == name).expect("a fail code") as u16
}

fn emitted(w: &World<'_>) -> Vec<String> {
    w.logged("emit:")
}

// ---- Each shape, and a task's way through -------------------------------------------

const BIRD_BRAIN: &str = r#"Brain(
    id: "m:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "m:seen", filter: Unreserved)],
    memories: ["m:seen", "m:pal"],
    kind: Some(Full(activities: [
        (id: "m:take", tree: "m:take_tree", rank: Fixed(2), targets: Memory("m:seen"),
         considerations: [(input: Script("weigh"), max: 1.0)]),
        (id: "m:rest", tree: "m:rest_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("tired"), max: 1.0)]),
    ])),
)
StateTree(id: "m:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Script("perch"), stop_within: 1.0), Script("fetch")]))
StateTree(id: "m:rest_tree", root: State(name: "rest",
    tasks: [MoveTo(target: Script("spot"), stop_within: 1.0), Script("nap")]))
"#;

const BIRD_MEMORIES: &str = r#"[
    MemoryKind(id: "m:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "m:pal", value: Entity, persist: true),
]"#;

const BIRD: &str = "component Bird {
    needs brain: Brain
    let perch: Marker
    var spot: Vec3? = none
    var naps = 0
    fn weigh(drop: ItemDrop) -> int {
        if drop.count > 2 { return 3 }
        return 1
    }
    fn tired() -> float { return 0.25 }
    fn calm() -> bool { return naps == 0 }
    fn fetch(drop: Entity) -> Outcome {
        defer { emit let_go() }
        wait 1s
        if drop == entity { return .failed(.taken) }
        return .done
    }
    fn nap() -> Outcome {
        defer { emit woke() }
        doze()
        naps += 1
        if naps > 1 { return .failed }
        return .done
    }
    fn doze() {
        defer { emit stirred() }
        wait 2s
    }
    event let_go()
    event woke()
    event stirred()
}
";

fn bird() -> Option<Compiled> {
    compile(
        BIRD,
        &[
            ("bird.brain.ron", BIRD_BRAIN),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    )
}

#[test]
fn each_shape_has_its_entry() {
    let Some(c) = bird() else { return };
    let mut w = World::new(&c);
    let creature = Creature::install(&mut w);
    creature.borrow_mut().drops.push(Drop {
        handle: 501,
        id: 5001,
        kind: "base:diamond".into(),
        count: 4,
        dropped_by: None,
    });
    // A score: a whole number made a float; nothing given to one that takes
    // nothing.
    assert_eq!(
        w.score(&body(&c, "Bird.weigh"), Given::Entity(501, 5001))
            .unwrap(),
        3.0
    );
    assert_eq!(
        w.score(&body(&c, "Bird.tired"), Given::Nothing).unwrap(),
        0.25
    );
    // A condition: its `bool`.
    assert!(w.condition(&body(&c, "Bird.calm"), Given::Nothing).unwrap());
    w.set_var("Bird", "naps", &[Val::I64(1)]);
    assert!(!w.condition(&body(&c, "Bird.calm"), Given::Nothing).unwrap());
    w.set_var("Bird", "naps", &[Val::I64(0)]);
    // A target that is a setting and one that is a `var`: the functions the
    // compiler makes for them.
    w.set_var("Bird", "perch", &[Val::I64(ENTITY_ID)]);
    assert_eq!(
        w.target(&body(&c, "Bird.perch"), Given::Nothing).unwrap(),
        Target::Entity(HANDLE)
    );
    assert_eq!(
        w.target(&body(&c, "Bird.spot"), Given::Nothing).unwrap(),
        Target::None
    );
    w.set_var(
        "Bird",
        "spot",
        &[Val::I32(1), Val::F64(1.0), Val::F64(2.0), Val::F64(3.0)],
    );
    assert_eq!(
        w.target(&body(&c, "Bird.spot"), Given::Nothing).unwrap(),
        Target::Position([1.0, 2.0, 3.0])
    );
}

#[test]
fn a_task_waits_with_its_frames_and_its_wake() {
    let Some(c) = bird() else { return };
    let mut w = World::new(&c);
    Creature::install(&mut w);
    let fetch = body(&c, "Bird.fetch");
    // Its start runs to its first wait: the frames and the tick it wakes at (1s at
    // 20 ticks a second).
    let TaskStep::Running { frames, wake } =
        w.task_start(&fetch, Given::Entity(501, 5001)).unwrap()
    else {
        panic!("paused at its wait");
    };
    assert_eq!(wake, 20);
    assert!(!frames.is_empty());
    // Asked early, it is still waiting, with the same frames, and runs nothing.
    w.m.host.now = 5;
    let before = w.m.host.log.len();
    assert_eq!(
        w.task_resume(&fetch, &frames, wake).unwrap(),
        TaskStep::Running {
            frames: frames.clone(),
            wake
        }
    );
    assert_eq!(w.m.host.log.len(), before);
    // Due: it carries on with what it was given, kept in its frame.
    w.m.host.now = 20;
    assert_eq!(
        w.task_resume(&fetch, &frames, wake).unwrap(),
        TaskStep::Done
    );
    assert_eq!(emitted(&w), ["emit:Bird.let_go"]);
    // Given its own entity, it fails with the reason it says.
    let TaskStep::Running { frames, wake } = w
        .task_start(&fetch, Given::Entity(HANDLE, ENTITY_ID))
        .unwrap()
    else {
        panic!("paused");
    };
    w.m.host.now = wake;
    assert_eq!(
        w.task_resume(&fetch, &frames, wake).unwrap(),
        TaskStep::Failed(fail(&c, "taken"))
    );
}

#[test]
fn a_stopped_task_runs_its_defers_innermost_first() {
    let Some(c) = bird() else { return };
    let mut w = World::new(&c);
    Creature::install(&mut w);
    let nap = body(&c, "Bird.nap");
    let TaskStep::Running { frames, .. } = w.task_start(&nap, Given::Nothing).unwrap() else {
        panic!("paused in `doze`");
    };
    // Two frames: the task's and the call it waits in.
    assert_eq!(frames.len(), 2);
    assert!(w.task_stop(&nap, &frames).unwrap(), "it unwinds");
    assert_eq!(emitted(&w), ["emit:Bird.stirred", "emit:Bird.woke"]);
    // It made no change but its `defer`s'.
    assert_eq!(w.int("Bird", "naps"), 0);
    // Run through, it answers `.done`, then `.failed` (`.other`) the next time.
    for want in [TaskStep::Done, TaskStep::Failed(fail(&c, "other"))] {
        let TaskStep::Running { frames, wake } = w.task_start(&nap, Given::Nothing).unwrap() else {
            panic!("paused");
        };
        w.m.host.now = wake;
        assert_eq!(w.task_resume(&nap, &frames, wake).unwrap(), want);
    }
}

// ---- The magpie -------------------------------------------------------------------

const FOLDER: &str = "examples/scripts/07-creature-hook";
const NEST: i64 = 900;
const NEST_ID: i64 = 9000;
const NUGGET: (i64, i64) = (501, 5001);

fn magpie() -> Option<Compiled> {
    let brain = read(&format!("{FOLDER}/magpie.brain.ron"));
    let memories = read(&format!("{FOLDER}/magpie.memories.ron"));
    compile(
        &read(&format!("{FOLDER}/magpie.pta")),
        &[
            ("magpie.brain.ron", &brain),
            ("magpie.memories.ron", &memories),
        ],
    )
}

/// The magpie's world: its nest placed (room for `room` stacks) and the drops it
/// can see: a gold nugget, a diamond, a pebble, and a coin a friend dropped.
fn magpie_world<'m>(c: &'m Compiled, room: usize) -> (World<'m>, Rc<RefCell<Creature>>) {
    let mut w = World::new(c);
    w.set_var("Magpie", "nest", &[Val::I64(NEST_ID)]);
    w.m.host.again = Some(Box::new(|id| (id == NEST_ID).then_some(NEST)));
    let creature = Creature::install(&mut w);
    {
        let mut m = creature.borrow_mut();
        m.nest_room = room;
        m.nest_at = [4.0, 64.0, -2.0];
        for (handle, kind, by) in [
            (501, "base:gold_nugget", None),
            (502, "base:diamond", None),
            (503, "base:pebble", None),
            (504, "base:copper_coin", Some((88, 5151))),
        ] {
            m.drops.push(Drop {
                handle,
                id: handle * 10 + 1,
                kind: kind.into(),
                count: 1,
                dropped_by: by,
            });
        }
    }
    (w, creature)
}

fn shininess(w: &mut World<'_>, c: &Compiled, handle: i64) -> f64 {
    w.score(
        &body(c, "Magpie.shininess"),
        Given::Entity(handle, handle * 10 + 1),
    )
    .unwrap()
}

/// The magpie picks the nugget up (the engine's `PickUp`): it is in its beak.
fn carrying(creature: &Rc<RefCell<Creature>>) {
    let mut m = creature.borrow_mut();
    let at = m.drops.iter().position(|d| d.handle == NUGGET.0).unwrap();
    let d = m.drops.remove(at);
    m.carry = Some(d);
}

#[test]
fn the_magpie_weighs_what_it_sees() {
    let Some(c) = magpie() else { return };
    let (mut w, creature) = magpie_world(&c, 4);
    assert_eq!(shininess(&mut w, &c, 501), 1.0, "its favourite");
    assert_eq!(shininess(&mut w, &c, 502), 0.6, "one it likes");
    assert_eq!(shininess(&mut w, &c, 503), 0.0, "a dull one");
    // Never from a friend: once remembered, the friend's drop is left.
    assert_eq!(shininess(&mut w, &c, 504), 0.6);
    creature
        .borrow_mut()
        .memories
        .insert("game:friend".into(), (88, 5151));
    assert_eq!(shininess(&mut w, &c, 504), 0.0);
    // Scoring changed nothing.
    assert!(w.logged("host:Brain.remember").is_empty());
    assert!(emitted(&w).is_empty());
    // Its nest, by the setting's entity.
    assert_eq!(
        w.target(&body(&c, "Magpie.nest"), Given::Nothing).unwrap(),
        Target::Entity(NEST)
    );
}

#[test]
fn the_magpie_hides_its_treasure() {
    let Some(c) = magpie() else { return };
    let (mut w, creature) = magpie_world(&c, 4);
    carrying(&creature);
    let hide = body(&c, "Magpie.hide_treasure");
    let TaskStep::Running { frames, wake } = w.task_start(&hide, Given::Nothing).unwrap() else {
        panic!("paused at its wait");
    };
    // It looked at its nest and played its tuck, then waited 0.6s.
    assert_eq!(creature.borrow().looks, [[4.0, 64.0, -2.0]]);
    assert_eq!(creature.borrow().plays, ["game:magpie_tuck"]);
    assert_eq!(wake, 12);
    w.m.host.now = wake;
    assert_eq!(w.task_resume(&hide, &frames, wake).unwrap(), TaskStep::Done);
    let m = creature.borrow();
    assert_eq!(m.nest, [("base:gold_nugget".to_string(), 1)]);
    assert!(
        m.carry.is_none() && m.ground.is_empty(),
        "nothing made or lost"
    );
    assert_eq!(emitted(&w), ["emit:Magpie.hid"]);
}

#[test]
fn a_full_nest_gives_up_and_drops_it_at_its_feet() {
    let Some(c) = magpie() else { return };
    let (mut w, creature) = magpie_world(&c, 0);
    carrying(&creature);
    let hide = body(&c, "Magpie.hide_treasure");
    let TaskStep::Running { frames, wake } = w.task_start(&hide, Given::Nothing).unwrap() else {
        panic!("paused at its wait");
    };
    w.m.host.now = wake;
    // The failed put undid the take with it (rule A), so the stack was still in
    // its beak, and the `defer` let go of it.
    assert_eq!(
        w.task_resume(&hide, &frames, wake).unwrap(),
        TaskStep::Failed(fail(&c, "full"))
    );
    let m = creature.borrow();
    assert!(m.nest.is_empty());
    assert!(m.carry.is_none());
    assert_eq!(m.ground, [("base:gold_nugget".to_string(), 1)]);
    assert!(emitted(&w).is_empty(), "no `hid`");
}

#[test]
fn stopped_at_its_wait_it_lets_go() {
    let Some(c) = magpie() else { return };
    let (mut w, creature) = magpie_world(&c, 4);
    carrying(&creature);
    let hide = body(&c, "Magpie.hide_treasure");
    let TaskStep::Running { frames, .. } = w.task_start(&hide, Given::Nothing).unwrap() else {
        panic!("paused at its wait");
    };
    // Hurt while it waits: the brain stops the task, and its `defer` runs.
    assert!(w.task_stop(&hide, &frames).unwrap());
    let m = creature.borrow();
    assert_eq!(m.ground, [("base:gold_nugget".to_string(), 1)]);
    assert!(m.nest.is_empty() && m.carry.is_none());
    assert!(emitted(&w).is_empty(), "no `hid`");
}

#[test]
fn a_gift_befriends() {
    let Some(c) = magpie() else { return };
    for (room, nest, ground) in [(4, 1, 0), (0, 0, 1)] {
        let (mut w, creature) = magpie_world(&c, room);
        // The engine lifts the given stack from the creature's slot: the run
        // holds it.
        let stack = {
            let mut m = creature.borrow_mut();
            m.held.push(Some(("base:diamond".into(), 1)));
            m.held.len() as i32
        };
        let given = body(&c, "given");
        let mut args = vec![Val::I32(stack), Val::I32(0), Val::I32(0), Val::I64(1)];
        args.extend(PLAYER);
        w.call(&given, &args).unwrap();
        let m = creature.borrow();
        // Into the nest, or beside it when full.
        assert_eq!(
            (m.nest.len(), m.ground.len()),
            (nest, ground),
            "room {room}"
        );
        // The giver's body is remembered, and the event is heard.
        assert_eq!(m.memories.get("game:friend"), Some(&(88, 5151)));
        assert_eq!(emitted(&w), ["emit:Magpie.befriended"]);
    }
}

/// The interpreter's front end over `backend`'s prelude, with its host's fail codes
/// in place, as the backend reads the prelude.
fn front(backend: &patina_manifold::Backend) -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&backend.hooks.fail_codes),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}
