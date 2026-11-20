//! lang-core-2 (`specs/lang-core-2.md`): lists, maps and kept things, in the engine.
//!
//! Stage 0: a `sync var target: Entity?` names its entity on a player's machine. The
//! engine sends each machine the entity as that machine knows it (its binding, with no
//! lasting id); a client component that reads the var draws towards the entity.

mod support;

use manifold_client_state::overlay::protocol::FrameShape;
use manifold_mod_test::{
    DrawnShape, ModTest, Presser, PresserOptions, ServeOptions, Server, Viewer, ViewerOptions,
};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-grapple";
const MARKER_PUBLIC: &str = "patina-grapple:marker--public";
const DT: f32 = 1.0 / 60.0;

/// The grapple's parts a body carries.
const GRAPPLE_PARTS: &[&str] = &[
    "patina-grapple:grapple",
    "patina-grapple:grapple--public",
    "patina-grapple:grapple--settings",
    "patina-grapple:cooldown",
    "patina-grapple:cooldown--settings",
    "patina-grapple:spotter",
    "patina-grapple:spotter--public",
];

/// A server component whose synced var names an entity, and a client component that
/// draws a line from its body's hand to that entity's hand.
const POINTER: &str = "component Marker {
    sync var target: Entity? = none
}

client component Pointer {
    needs marker: Marker

    on frame {
        if let t = marker.target {
            draw.line(from: entity.socket(@base:hand_r), to: t.socket(@base:hand_r))
        }
    }
}
";

struct Rig {
    _session: Session,
    server: Server,
    presser: Presser,
    viewer: Viewer,
    _tmp: tempfile::TempDir,
}

/// The grapple with `extra` scripts beside it, every body carrying the grapple and
/// `parts`; a player who presses and one who watches.
fn rig(extra: &[(&str, &str)], parts: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    for (name, text) in extra {
        std::fs::write(dir.join("scripts").join(name), text).unwrap();
    }
    let standins = repo().join("tests/mods/base-standins");
    let mut session = Session::open(&dir, std::slice::from_ref(&standins));
    let grapple = session.file("grapple.pta");
    session
        .save("grapple.pta", &grapple)
        .expect("the grapple and the extra scripts compile");
    let players = tmp.path().join("patina-e2e-core2");
    let mut carried: Vec<&str> = GRAPPLE_PARTS.to_vec();
    carried.extend(parts);
    player_pack(&players, "patina-e2e-core2", &carried, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&standins)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-core2:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Pointing",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    let mut viewer = server
        .join_viewer("Watcher", ViewerOptions { player_model: None })
        .expect("another player joins");
    server
        .step_with_viewers(&mut [&mut presser], &mut [&mut viewer], 60)
        .unwrap();
    Rig {
        _session: session,
        server,
        presser,
        viewer,
        _tmp: tmp,
    }
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_viewers(&mut [&mut self.presser], &mut [&mut self.viewer], ticks)
            .unwrap();
    }
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Write part `key` of `entity` on the server, as its server code would.
fn set_part(server: &mut Server, entity: u64, key: &str, bytes: Vec<u8>) {
    let id = patina_manifold::decls::type_id(key);
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(entity).unwrap();
            let tick = world.tick() as u64;
            let mut bag = world
                .hecs_ref()
                .get::<&mut manifold_engine::DynComponents>(e.0)
                .unwrap();
            bag.set(id, bytes, tick);
        })
        .unwrap();
}

fn lines(shapes: &[DrawnShape]) -> Vec<Option<([f64; 3], [f64; 3])>> {
    shapes
        .iter()
        .filter(|s| matches!(s.shape, FrameShape::Line { .. }))
        .map(DrawnShape::ends)
        .collect()
}

fn near(a: [f64; 3], b: glam::Vec3, within: f64) -> bool {
    let b = [f64::from(b.x), f64::from(b.y), f64::from(b.z)];
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= within)
}

/// Found on main (lang-core-2 stage 0): every player's machine read a synced entity
/// var as `none`, so nothing drew towards it. The compiler now takes the handle a
/// machine is sent (no lasting id) as the entity; the line is then drawn, but its far
/// end names the server's binding, which the player's machine cannot resolve
/// (`overlay/frame.rs` resolves `hecs::Entity::from_bits`). The engine's E1 gives a
/// guest that reads a part on a player's machine that machine's own entity.
#[test]
#[ignore = "needs engine E1: a client guest's read of an EntityRef gives the client's own entity"]
fn a_synced_entity_var_names_its_entity_on_a_players_machine() {
    let mut r = rig(
        &[("pointer.pta", POINTER)],
        &[
            "patina-grapple:marker",
            MARKER_PUBLIC,
            "patina-grapple:pointer",
        ],
    );
    r.viewer.frame(DT);
    assert!(
        lines(&r.viewer.shapes(MOD)).is_empty(),
        "no target yet, no line"
    );

    // The presser's marker names the watcher's body, as server code would set it.
    let presser = r.presser.player_id().unwrap();
    let watcher = r.viewer.player_id().unwrap();
    let presser_body = support::body_of(&mut r.server, presser).unwrap();
    let watcher_body = support::body_of(&mut r.server, watcher).unwrap();
    let lasting = support::durable(&mut r.server, watcher_body);
    let mut bytes = vec![1u8];
    varint(&mut bytes, watcher_body);
    varint(&mut bytes, lasting);
    set_part(&mut r.server, presser_body, MARKER_PUBLIC, bytes);
    r.step(5);

    let report = r.viewer.frame(DT);
    let drawn = lines(&r.viewer.shapes(MOD));
    let at = support::position(&mut r.server, watcher_body);
    eprintln!(
        "lines on the watcher's machine: {drawn:?}; watcher at {at:?}; frame {report:?}; problems {:?}",
        r.viewer.problems()
    );
    assert_eq!(drawn.len(), 1, "the presser's body points at the watcher");
    let (_, to) = drawn[0].expect("both ends resolve on the watcher's machine");
    assert!(near(to, at, 2.5), "to the watcher's hand: {to:?} by {at:?}");
    assert!(r.viewer.problems().is_empty(), "{:?}", r.viewer.problems());

    // The target cleared: nothing is drawn.
    set_part(&mut r.server, presser_body, MARKER_PUBLIC, vec![0u8]);
    r.step(5);
    r.viewer.frame(DT);
    assert!(
        lines(&r.viewer.shapes(MOD)).is_empty(),
        "no target, no line"
    );
}

// ---- stage 2: lists kept in component vars, through a save and a load -------------

const KEEP_MOD: &str = "patina-core2";
const KEEP_PACK: &str = "patina-core2-pack";
const KEEP: &str = "patina-core2:keep";
const KEEP_PUBLIC: &str = "patina-core2:keep--public";

const KEEP_TOML: &str = r#"[package]
id = "patina-core2"
name = "patina-core2"
display_name = "Patina lang-core-2"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_core2.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const KEEP_WORLD: &str = r#"ScopeComponents(
    id: "patina-core2:world",
    scope: World,
    components: ["patina-core2:keep"],
)
"#;

/// The first release: lists filled when the first player joins.
const KEEP_V1: &str = "struct Spot {
    x: int
    tag: string
}

component Keep {
    var nums: [int] = [1, 2]
    var queue: [Player] = []
    var spots: [Spot] = []
    var grid: [[int]] = []
    sync var shown: [int] = []
    sync var joins = 0

    on player_joined(player: Player) {
        joins += 1
        if joins == 1 {
            nums.add(3)
            nums[0] += 10
            queue.add(player)
            spots.add(Spot(x: 1, tag: \"a\"))
            spots.insert(Spot(x: 2, tag: \"b\"), at: 0)
            grid.add([4, 5])
            grid.add([])
            shown = [7, 8, 9]
        }
    }
}
";

/// The second: `Spot` has a field more, with a default.
fn keep_v2() -> String {
    KEEP_V1.replace(
        "    tag: string\n}",
        "    tag: string\n    tries: int = 3\n}",
    )
}

fn keep_serve(tmp: &std::path::Path) -> (Server, manifold_mod_test::Client) {
    let booted = ModTest::at(tmp.join(KEEP_MOD))
        .with_dev_mod(tmp.join(KEEP_PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{KEEP_PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p))
            .is_some()
        {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step_with(&mut [&mut ada], 40).unwrap();
    (server, ada)
}

/// The entity carrying `Keep`.
fn keep_carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(KEEP);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(manifold_ecs::Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
        .expect("the world's carrier")
}

/// `Keep`'s server part, read: the lists, a player's id for each in `queue`, and
/// each spot's fields as ints and text.
#[derive(Debug, PartialEq)]
struct Kept {
    nums: Vec<i64>,
    queue: usize,
    spots: Vec<(i64, String, Option<i64>)>,
    grid: Vec<Vec<i64>>,
}

fn kept(server: &mut Server, tries: bool) -> Kept {
    let carrier = keep_carrier(server);
    let b = support::part(server, carrier, KEEP);
    let at = &mut 0;
    let ints = |b: &[u8], at: &mut usize| -> Vec<i64> {
        let n = support::varint(b, at);
        (0..n).map(|_| support::int_at(b, at)).collect()
    };
    let nums = ints(&b, at);
    let queue = support::varint(&b, at) as usize;
    for _ in 0..queue {
        support::varint(&b, at);
        support::varint(&b, at);
    }
    let n = support::varint(&b, at);
    let mut spots = Vec::new();
    for _ in 0..n {
        let x = support::int_at(&b, at);
        let len = support::varint(&b, at) as usize;
        let tag = String::from_utf8(b[*at..*at + len].to_vec()).unwrap();
        *at += len;
        let t = tries.then(|| support::int_at(&b, at));
        spots.push((x, tag, t));
    }
    let n = support::varint(&b, at);
    let grid = (0..n).map(|_| ints(&b, at)).collect();
    assert_eq!(*at, b.len(), "the whole part read: {b:?}");
    Kept {
        nums,
        queue,
        spots,
        grid,
    }
}

#[test]
fn list_vars_through_a_save_a_load_and_an_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(KEEP_MOD);
    support::write(&dir, "mod.toml", KEEP_TOML);
    support::write(&dir, "data/scope_components/world.ron", KEEP_WORLD);
    support::write(&dir, "scripts/keep.pta", KEEP_V1);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the first release compiles: {e:#?}"));
    player_pack(&tmp.path().join(KEEP_PACK), KEEP_PACK, &[], true);

    let (mut server, ada) = keep_serve(tmp.path());
    let first = kept(&mut server, false);
    let want = Kept {
        nums: vec![11, 2, 3],
        queue: 1,
        spots: vec![(2, "b".into(), None), (1, "a".into(), None)],
        grid: vec![vec![4, 5], vec![]],
    };
    assert_eq!(first, want, "what the join put in them");
    // The synced list, as a player's machine was sent it: `[7, 8, 9]` and one join.
    let sent = support::sent(&mut server, &ada, KEEP_PUBLIC);
    let shown: Vec<Vec<i64>> = sent
        .iter()
        .map(|(_, b)| {
            let at = &mut 0;
            let n = support::varint(b, at);
            (0..n).map(|_| support::int_at(b, at)).collect()
        })
        .collect();
    assert_eq!(
        shown,
        [vec![7, 8, 9]],
        "the synced list reached ada's machine"
    );
    assert!(
        support::problems(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );
    drop(ada);
    server.shutdown().unwrap();

    // The second release, built over the first's shape ledger, then loaded from the
    // first's save: the lists as saved, each spot's new field at its default.
    session
        .save("keep.pta", &keep_v2())
        .unwrap_or_else(|e| panic!("the second release compiles: {e:#?}"));
    let (mut server, _ada) = keep_serve(tmp.path());
    let second = kept(&mut server, true);
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:#?}");
    assert_eq!(
        second,
        Kept {
            spots: vec![(2, "b".into(), Some(3)), (1, "a".into(), Some(3))],
            ..want
        },
        "the lists as saved; each spot's new field at its default"
    );
    server.shutdown().unwrap();
}
