use super::*;

/// The example's brain file, as the corpus writes it.
const MAGPIE: &str = include_str!("../../../../examples/scripts/07-creature-hook/magpie.brain.ron");

fn at(text: &str, r: TextRange) -> &str {
    &text[r.start as usize..r.end as usize]
}

/// The host's places, from the engine's `host.json` (`PATINA_MANIFOLD_ENGINE`,
/// or the checkout linked at `engine/`). With neither the test fails;
/// `PATINA_SKIP_ENGINE_TESTS=1` skips it.
fn slots() -> Option<Slots> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine"));
    let path = engine.join("crates/manifold-wasm-abi/wit/host.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        if std::env::var_os("PATINA_SKIP_ENGINE_TESTS").is_some_and(|v| v == "1") {
            return None;
        }
        panic!("no engine at {}", path.display());
    };
    let d = patina_host::HostDescription::parse(&text).expect("host.json");
    Some(Slots::of(&d.brain_hooks.expect("the brain hook tables")))
}

fn read(file: &str, text: &str) -> BrainData {
    super::read(file, text, &slots().expect("an engine"))
}

#[test]
fn the_corpus_form_reads_a_brain_and_a_tree() {
    let d = read("magpie.brain.ron", MAGPIE);
    assert_eq!(d.brains.len(), 1);
    assert_eq!(d.trees.len(), 1);
    let b = &d.brains[0];
    assert_eq!(b.key, "game:magpie");
    assert_eq!(at(MAGPIE, b.key_range), "game:magpie");
    assert_eq!(
        b.memories
            .iter()
            .map(|(m, _)| m.as_str())
            .collect::<Vec<_>>(),
        ["game:shiny_drop", "game:friend", "manifold:last_hurt_by"]
    );
    assert_eq!(b.drop_memories, ["game:shiny_drop"]);
    let ids: Vec<_> = b.activities.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["game:steal", "game:follow_friend", "game:flee"]);
    assert_eq!(
        b.activities[0].targets,
        TargetSource::Memory("game:shiny_drop".into())
    );
    assert_eq!(b.activities[0].tree, "game:magpie_steal");
    assert_eq!(b.activities[2].targets, TargetSource::None);
    // One script in the brain: the steal's first consideration.
    assert_eq!(b.slots.len(), 1);
    let s = &b.slots[0];
    assert_eq!(
        (s.name.as_str(), s.shape, s.activity.as_deref()),
        ("shininess", SlotShape::Score, Some("game:steal"))
    );
    assert_eq!(at(MAGPIE, s.range), "shininess");
    assert_eq!(s.line, 17);
    let t = &d.trees[0];
    assert_eq!(t.key, "game:magpie_steal");
    let slots: Vec<_> = t.slots.iter().map(|s| (s.name.as_str(), s.shape)).collect();
    assert_eq!(
        slots,
        [
            ("nest", SlotShape::Target),
            ("hide_treasure", SlotShape::Task)
        ]
    );
}

#[test]
fn the_engine_form_reads_the_same() {
    // One list a file, the impulse inside `Full`, the tree in a file of its
    // own: the same brain, the same slots.
    let brain = r#"// a comment: Script("not_one")
[
    Brain(
        id: "m:magpie",
        senses: [Damage, Items(radius: 16.0, write: "m:shiny_drop", filter: Unreserved)],
        memories: ["m:shiny_drop"],
        awareness: Some("m:creature"),
        presentation_activities: ["idle", "carry"],
        kind: Some(Full(keep_ratio: 0.9,
            impulses: [(on: Event([Memory("m:friend")]), activity: Some("m:follow"), rank: 4)],
            activities: [
                (id: "m:steal", tree: "m:steal", rank: Fixed(2), targets: Memory("m:shiny_drop"),
                 considerations: [(input: Script("shininess"), max: 1.0)]),
            ])),
    ),
]"#;
    let d = read("data/brains/magpie.ron", brain);
    assert_eq!(d.brains.len(), 1);
    let b = &d.brains[0];
    assert_eq!(b.drop_memories, ["m:shiny_drop"]);
    assert_eq!(b.slots.len(), 1, "a comment is not data: {:?}", b.slots);
    assert_eq!(b.slots[0].shape, SlotShape::Score);
    assert_eq!(b.slots[0].activity.as_deref(), Some("m:steal"));
    let tree = r#"[StateTree(id: "m:steal", root: State(name: "hide", tasks: [Script("hide_treasure")]))]"#;
    let d = read("data/state_trees/magpie.ron", tree);
    assert_eq!(d.trees[0].slots[0].shape, SlotShape::Task);
}

#[test]
fn every_place_a_script_stands() {
    let text = r#"
Brain(
    id: "m:b",
    invariants: [Not(Script("i_not")), Script("i_bare")],
    kind: Some(Full(
        impulses: [(on: Event([Script("startled")]), when: Some(Script("w")), activity: Some("m:a"), rank: 4)],
        activities: [
            (id: "m:a", tree: "m:t", rank: Dynamic(cases: [(Script("r"), 3)], default: 1),
             targets: Script("pick"),
             invariants: [All([Script("all_one"), Any([Script("any_one")])])],
             considerations: [(input: Script("score"))]),
        ])),
)
StateTree(
    id: "m:t",
    root: Group(name: "g", enter: Some(Script("g_enter")), children: [
        State(name: "s", enter: Some(Script("s_enter")),
              transitions: [(on: Event([Script("ev")]), guard: Some(Script("guard")), to: Next)],
              tasks: [
                  MoveTo(target: Script("go")),
                  PickUp(item: Script("thing"), reach: 1.0, socket: "mouth"),
                  ClaimSlot(object: Script("obj")),
                  SetMemory(kind: "m:k", value: Script("val")),
                  FollowPath(path: Script("road")),
                  Script("step"),
              ]),
    ]),
)
"#;
    let d = read("all.brain.ron", text);
    let mut got: Vec<(String, SlotShape)> = d
        .brains
        .iter()
        .flat_map(|b| b.slots.iter())
        .chain(d.trees.iter().flat_map(|t| t.slots.iter()))
        .map(|s| (s.name.clone(), s.shape))
        .collect();
    got.sort();
    use SlotShape::*;
    let mut want: Vec<(String, SlotShape)> = [
        ("i_not", Condition),
        ("i_bare", Condition),
        ("startled", Event),
        ("w", Condition),
        ("r", Condition),
        ("pick", Target),
        ("all_one", Condition),
        ("any_one", Condition),
        ("score", Score),
        ("g_enter", Condition),
        ("s_enter", Condition),
        ("ev", Event),
        ("guard", Condition),
        ("go", Target),
        ("thing", Target),
        ("obj", Target),
        ("val", Target),
        ("road", Target),
        ("step", Task),
    ]
    .into_iter()
    .map(|(n, s)| (n.to_string(), s))
    .collect();
    want.sort();
    assert_eq!(got, want);
    // The activity's own: its rank's case, its targets, invariants and score.
    let b = &d.brains[0];
    let of = |n: &str| {
        b.slots
            .iter()
            .find(|s| s.name == n)
            .unwrap()
            .activity
            .clone()
    };
    assert_eq!(of("pick").as_deref(), Some("m:a"));
    assert_eq!(of("score").as_deref(), Some("m:a"));
    assert_eq!(of("startled"), None);
    assert_eq!(b.activities[0].targets, TargetSource::Script("pick".into()));
}

#[test]
fn memory_kinds() {
    let text = r#"[
    MemoryKind(id: "m:shiny_drop", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "m:friend", value: Entity, persist: true),
    MemoryKind(id: "m:seen", value: EntityList(3)),
    MemoryKind(id: "m:odd", value: Shape),
]"#;
    let d = read("data/memories/m.ron", text);
    let kinds: Vec<_> = d
        .memory_kinds
        .iter()
        .map(|k| (k.key.as_str(), k.value.clone(), k.persist))
        .collect();
    assert_eq!(
        kinds,
        [
            ("m:shiny_drop", MemoryType::Entity, false),
            ("m:friend", MemoryType::Entity, true),
            ("m:seen", MemoryType::EntityList(3), false),
            ("m:odd", MemoryType::Unknown("Shape".into()), false),
        ]
    );
    assert!(is_brain_file("data/memories/m.ron"));
    assert!(!is_brain_file("data/items/m.ron"));
}
