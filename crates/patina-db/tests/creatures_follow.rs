//! Creatures, batch 1 (`specs/creatures-1.md`): a script following its creature's
//! brain along [H6, H7], checked against Manifold's real host bundle and run in the
//! interpreter, whose creature answers the brain's members.
//!
//! - `brain.activity` and `brain.target` read what the brain runs and what it is
//!   about, in a score as anywhere: none while it idles.
//! - `on brain.activity_changed(from:, to:)` and `on brain.target_changed(from:,
//!   to:)` are heard through `needs brain: Brain`, naming as many values as they
//!   want.
//! - `brain.keep_awake = …` is set and never read (P0226, P0227).
//! - A memory of a tick is a `time` (how long ago), of a list of entities an
//!   `[Entity]`; a tag's a `Tag?` (engine E2, creatures-1b).
//!
//! Without an engine it fails (`review_driver_support/engine.rs`).

use patina_interp::Val;
use patina_interp::creature::Creature;
use patina_interp::front::{Checked, Compiled, render};
use patina_interp::world::{Given, World};
use patina_sema::{Assets, Diagnostic, Severity};

#[path = "review_driver_support/engine.rs"]
mod engine;

fn read(rel: &str) -> String {
    std::fs::read_to_string(engine::root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

const BIRD_BRAIN: &str = r#"Brain(
    id: "m:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "m:seen", filter: Unreserved)],
    memories: ["m:seen"],
    kind: Some(Full(activities: [
        (id: "m:take", tree: "m:take_tree", rank: Fixed(2), targets: Memory("m:seen"),
         considerations: [(input: Script("keen"), max: 1.0)]),
        (id: "m:rest", tree: "m:take_tree", rank: Fixed(1), targets: None),
    ])),
)
StateTree(id: "m:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Memory("m:seen"), stop_within: 1.0)]))
"#;

const BIRD_MEMORIES: &str = r#"[
    MemoryKind(id: "m:seen", value: Entity, ttl: Some(2.0)),
]"#;

/// The catalog with the brain files `data` (name, text) read in.
fn assets(data: &[(&str, &str)]) -> Option<Assets> {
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
    Some(assets)
}

/// The bird's brain files for `src`: its brain names `keen` only where `src` has it.
fn data_for(src: &str) -> Vec<(&'static str, String)> {
    let brain = if src.contains("fn keen") {
        BIRD_BRAIN.to_string()
    } else {
        BIRD_BRAIN.replace(
            ",\n         considerations: [(input: Script(\"keen\"), max: 1.0)]),",
            "),",
        )
    };
    vec![
        ("bird.brain.ron", brain),
        ("bird.memories.ron", BIRD_MEMORIES.to_string()),
    ]
}

fn data_assets(src: &str) -> Option<Assets> {
    let data = data_for(src);
    let borrowed: Vec<(&str, &str)> = data.iter().map(|(a, b)| (*a, b.as_str())).collect();
    assets(&borrowed)
}

/// `src` checked with `assets`, over the engine's prelude and its fail codes.
fn check_with(src: &str, assets: &Assets) -> Checked {
    let backend = engine::backend().expect("an engine: the assets were read with it");
    front(&backend).check_with(src, assets)
}

/// `src` checked and lowered with the bird's brain.
fn compile(src: &str) -> Option<Compiled> {
    let assets = data_assets(src)?;
    let checked = check_with(src, &assets);
    match checked.compiled {
        Some(c) => Some(c),
        None => panic!(
            "the script has errors:\n{}",
            render(src, &checked.diagnostics)
        ),
    }
}

/// `src`'s errors with the bird's brain: (code, the text at each).
fn errors(src: &str) -> Option<Vec<(String, String)>> {
    let assets = data_assets(src)?;
    let checked = check_with(src, &assets);
    Some(
        checked
            .diagnostics
            .iter()
            .filter(|d: &&Diagnostic| d.severity == Severity::Error)
            .map(|d| {
                let r = d.range;
                let text = src
                    .get(r.start as usize..r.end as usize)
                    .unwrap_or("")
                    .to_string();
                (d.code.to_string(), text)
            })
            .collect(),
    )
}

fn body(c: &Compiled, name: &str) -> String {
    c.bodies
        .iter()
        .map(|b| b.qualified.clone())
        .find(|q| q.ends_with(name))
        .unwrap_or_else(|| panic!("no `{name}`"))
}

// ---- 1. `brain.activity` and `brain.target` -------------------------------------

const FOLLOWER: &str = "component Bird {
    needs brain: Brain
    fn keen(drop: Entity) -> float {
        if brain.activity == @m:take && brain.target == drop { return 1.0 }
        if brain.activity == none { return 0.5 }
        return 0.0
    }
    fn busy() -> bool {
        return brain.activity != none
    }
}
";

#[test]
fn a_score_reads_the_activity_and_its_target() {
    let Some(c) = compile(FOLLOWER) else { return };
    let mut w = World::new(&c);
    let creature = Creature::install(&mut w);
    let keen = body(&c, "Bird.keen");
    let busy = body(&c, "Bird.busy");
    // Idle: no activity, no target.
    assert_eq!(w.score(&keen, Given::Entity(501, 5001)).unwrap(), 0.5);
    assert!(!w.condition(&busy, Given::Nothing).unwrap());
    // Taking the drop it is asked about.
    creature.borrow_mut().activity = Some("m:take".into());
    creature.borrow_mut().target = Some((501, 5001));
    assert_eq!(w.score(&keen, Given::Entity(501, 5001)).unwrap(), 1.0);
    assert!(w.condition(&busy, Given::Nothing).unwrap());
    // Taking another one.
    creature.borrow_mut().target = Some((502, 5002));
    assert_eq!(w.score(&keen, Given::Entity(501, 5001)).unwrap(), 0.0);
    // Resting: an activity with no target.
    creature.borrow_mut().activity = Some("m:rest".into());
    creature.borrow_mut().target = None;
    assert_eq!(w.score(&keen, Given::Entity(501, 5001)).unwrap(), 0.0);
    let _ = Val::I32(0);
}

#[test]
fn an_activity_is_one_the_brain_declares() {
    let src = "component Bird {
    needs brain: Brain
    fn keen(drop: Entity) -> float {
        if brain.activity == @m:sleep { return 1.0 }
        return 0.0
    }
}
";
    let Some(errs) = errors(src) else { return };
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].1, "@m:sleep", "{errs:?}");
}

// ---- 2. `on brain.activity_changed` and `on brain.target_changed` ---------------

const WATCHER: &str = "component Bird {
    needs brain: Brain
    var switches = 0
    var took = false
    var chasing = false
    on brain.activity_changed(from: Activity?, to: Activity?) {
        switches += 1
        took = to == @m:take
    }
    on brain.target_changed(from: Entity?, to: Entity?) {
        chasing = to != none
    }
}
";

#[test]
fn a_handler_follows_the_activity_and_its_target() {
    let Some(errs) = errors(WATCHER) else { return };
    assert!(errs.is_empty(), "{errs:?}");
    // A handler may name fewer of the values, or none.
    let src = "component Bird {
    needs brain: Brain
    var switches = 0
    on brain.activity_changed(from: Activity?) {
        switches += 1
    }
    on brain.target_changed {
        switches += 1
    }
}
";
    let Some(errs) = errors(src) else { return };
    assert!(errs.is_empty(), "{errs:?}");
}

#[test]
fn a_brain_has_no_other_changes() {
    let src = "component Bird {
    needs brain: Brain
    var switches = 0
    on brain.activity_change(from: Activity?, to: Activity?) {
        switches += 1
    }
}
";
    let Some(errs) = errors(src) else { return };
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0, "P0501", "{errs:?}");
}

// ---- 3. `brain.keep_awake = true` ----------------------------------------------

#[test]
fn code_pins_its_creature_awake() {
    let src = "component Bird {
    needs brain: Brain
    fn rouse(awake: bool) {
        brain.keep_awake = awake
    }
}
";
    let Some(c) = compile(src) else { return };
    let mut w = World::new(&c);
    let creature = Creature::install(&mut w);
    let rouse = body(&c, "Bird.rouse");
    w.call(&rouse, &[Val::I32(1)]).unwrap();
    assert!(creature.borrow().keep_awake);
    w.call(&rouse, &[Val::I32(0)]).unwrap();
    assert!(!creature.borrow().keep_awake);
}

#[test]
fn keep_awake_is_set_not_read() {
    let read = "component Bird {
    needs brain: Brain
    fn awake() -> bool {
        return brain.keep_awake
    }
}
";
    let Some(errs) = errors(read) else { return };
    assert_eq!(errs, [("P0226".to_string(), "keep_awake".to_string())]);
    let added = "component Bird {
    needs brain: Brain
    fn rouse() {
        brain.keep_awake += true
    }
}
";
    let Some(errs) = errors(added) else { return };
    assert_eq!(errs, [("P0227".to_string(), "+=".to_string())]);
    let typed = "component Bird {
    needs brain: Brain
    fn rouse() {
        brain.keep_awake = 1
    }
}
";
    let Some(errs) = errors(typed) else { return };
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].1, "1", "{errs:?}");
}

// ---- 4. Memories of a tick and of a list of entities ----------------------------

const FLOCK_MEMORIES: &str = r#"[
    MemoryKind(id: "m:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "m:flock", value: EntityList(3)),
    MemoryKind(id: "m:fed", value: Tick),
    MemoryKind(id: "m:mood", value: Tag),
]"#;

const FLOCK_BRAIN: &str = r#"Brain(
    id: "m:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "m:seen", filter: Unreserved)],
    memories: ["m:seen", "m:flock", "m:fed", "m:mood"],
    kind: Some(Full(activities: [
        (id: "m:take", tree: "m:take_tree", rank: Fixed(2), targets: Memory("m:seen")),
    ])),
)
StateTree(id: "m:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Memory("m:seen"), stop_within: 1.0)]))
"#;

fn flock_assets() -> Option<Assets> {
    assets(&[
        ("bird.brain.ron", FLOCK_BRAIN),
        ("bird.memories.ron", FLOCK_MEMORIES),
    ])
}

const FLOCK: &str = "component Bird {
    needs brain: Brain
    fn gather(a: Entity, b: Entity) -> int {
        brain.remember(@m:flock, value: [a, b])
        let got = brain.recall(@m:flock) ?? []
        if got[1] != b { return -1 }
        return got.count
    }
    fn fed() {
        brain.remember(@m:fed, value: 0s)
    }
    fn hungry() -> float {
        let ago = brain.recall(@m:fed) ?? 1h
        return ago / 1min
    }
}
";

#[test]
fn a_list_and_a_tick_are_remembered_as_their_kinds_say() {
    let Some(assets) = flock_assets() else { return };
    let checked = check_with(FLOCK, &assets);
    let Some(c) = checked.compiled else {
        panic!("{}", render(FLOCK, &checked.diagnostics));
    };
    let mut w = World::new(&c);
    let creature = Creature::install(&mut w);
    let gather = body(&c, "Bird.gather");
    let got = w
        .call(
            &gather,
            &[Val::I64(11), Val::I64(1011), Val::I64(12), Val::I64(1012)],
        )
        .unwrap();
    assert_eq!(got, [Val::I64(2)]);
    // A tick: fed now is remembered as `0s` ago, and read as how long ago.
    let hungry = body(&c, "Bird.hungry");
    w.call(&body(&c, "Bird.fed"), &[]).unwrap();
    assert_eq!(
        creature.borrow().values.get("m:fed"),
        Some(&vec![Val::F64(0.0)])
    );
    creature
        .borrow_mut()
        .values
        .insert("m:fed".into(), vec![Val::F64(90.0)]);
    assert_eq!(w.score(&hungry, Given::Nothing).unwrap(), 1.5);
}

#[test]
fn a_tag_is_recalled_and_forgotten_by_its_key() {
    let src = "component Bird {
    needs brain: Brain
    fn calm() {
        brain.forget(@m:mood)
    }
    fn moody() -> bool {
        let t: Tag? = brain.recall(@m:mood)
        return t != none
    }
}
";
    let Some(assets) = flock_assets() else { return };
    let checked = check_with(src, &assets);
    let errs: Vec<&str> = checked
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code)
        .collect();
    assert!(errs.is_empty(), "{}", render(src, &checked.diagnostics));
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
