//! TIER-2's language rules D1 to D5 end to end, in a headless Manifold server with a
//! viewing player's machine (the engine's own client world): one mod, written here.
//!
//! - D5: `on start` runs once on the realm's carrier and once on each body, on the
//!   component's first tick;
//! - D4: a constant and a function at the top of the file, used by a component;
//! - D1: client code sends a request carrying a `Vec3`, a `BlockPos` and an `Entity`
//!   (its own body, as the id this connection's server gave it), on the realm's
//!   carrier; the server finds the body again and the handler runs with the values;
//! - D2: client code reads a need's setting, and `entity.position`, where the body
//!   is drawn on the viewer's machine (its model's root, near the server's place);
//! - D3: client code reads its realm's component (`realm.Board.wave`), found by the
//!   engine's scope-carrier marker, and a component on an entity it holds
//!   (`entity.Gauge.level`), through the engine's client `component-reads`.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use support::{Session, player_pack, write};

const MOD: &str = "patina-drules";
const PACK: &str = "patina-e2e-drules";
const DT: f32 = 1.0 / 60.0;

const MANIFEST: &str = r#"[package]
id = "patina-drules"
name = "patina-drules"
display_name = "Patina language rules D1 to D5"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_drules.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// D4: a constant and a function at the top of the file.
let bonus = 2

fn doubled(n: int) -> int => n * 2

// On the default realm's carrier.
component Board {
    sync var started = 0
    sync var wave = 0
    sync var aimed = 0
    sync var height = 0m
    sync var row = 0

    // D5
    on start {
        started += 1
        wave = doubled(bonus) + 1
    }

    // D1
    on request aim(player: Player, at: Vec3, cell: BlockPos, target: Entity) {
        aimed += 1
        height = at.y
        row = cell.z
    }
}

// On every player's body.
component Gauge {
    let reach = 6m
    sync var level = 3
    sync var started = 0
    sync var aim: Vec3? = none
    var secret = 0

    on start {
        started += 1
        aim = entity.position
    }
}

client component Sight {
    needs gauge: Gauge
    var wave = 0
    var reach = 0m
    var level = 0
    var sent = 0

    on frame {
        // D2: a need's setting.
        reach = gauge.reach
        // D3: a component on an entity it holds, and its realm's.
        level = entity.Gauge.level
        wave = realm.Board.wave
        // D1: a place, a cell and a thing, about the realm's carrier.
        if sent == 0 && entity == me {
            if let at = gauge.aim {
                sent = 1
                requests.send(Board.aim, at: at, cell: BlockPos(x: 4, y: 64, z: -2), target: entity, on: realm.carrier)
            }
        }
    }
}

// D2: where its entity is drawn this frame.
client component Marker {
    var frames = 0
    var drawn = 0m

    on frame {
        frames += 1
        drawn = entity.position.y
    }
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-drules:realm",
    scope: Realm("manifold:default"),
    components: ["patina-drules:board"],
)
"#;

const PARTS: &[&str] = &[
    "patina-drules:gauge",
    "patina-drules:gauge--public",
    "patina-drules:gauge--settings",
    "patina-drules:sight",
    "patina-drules:marker",
];

struct Rig {
    server: Server,
    viewer: Viewer,
    _tmp: tempfile::TempDir,
    _session: Session,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/drules.pta", SCRIPT);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let viewer = server
        .join_viewer("Bo", ViewerOptions { player_model: None })
        .expect("a player joins");
    Rig {
        server,
        viewer,
        _tmp: tmp,
        _session: session,
    }
}

impl Rig {
    /// `n` ticks, each with a frame on the viewer's machine after it.
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [], &mut [&mut self.viewer], 1)
                .unwrap();
            self.viewer.frame(DT);
        }
    }

    fn body(&mut self) -> u64 {
        let player = self.viewer.player_id().expect("joined");
        support::body_of(&mut self.server, player).expect("its body")
    }

    /// A client part of the viewer's own body, on its machine.
    fn mine(&self, key: &str) -> Vec<u8> {
        let me = self.viewer.local_player().expect("the viewer's body");
        self.viewer
            .component(me.entity, key)
            .unwrap_or_else(|| panic!("`{key}` on this machine"))
    }
}

#[test]
fn the_language_rules_d1_to_d5_on_the_engine() {
    let mut r = rig();
    r.run(90);
    let problems = support::problems(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");

    // D5 and D4: once on the realm's carrier, with the top of the file's sum.
    let carrier = support::realm_carrier(&mut r.server);
    let board = support::part(&mut r.server, carrier, "patina-drules:board--public");
    let mut at = 0;
    let started = support::int_at(&board, &mut at);
    let wave = support::int_at(&board, &mut at);
    let aimed = support::int_at(&board, &mut at);
    let height = support::f64_at(&board, &mut at);
    let row = support::int_at(&board, &mut at);
    assert_eq!(
        (started, wave),
        (1, 5),
        "on start ran once, with doubled(bonus) + 1"
    );

    // D5 on the body, which kept where it started.
    let body = r.body();
    let gauge = support::part(&mut r.server, body, "patina-drules:gauge--public");
    let mut g = 0;
    let level = support::int_at(&gauge, &mut g);
    let body_started = support::int_at(&gauge, &mut g);
    assert_eq!((level, body_started), (3, 1));
    assert_eq!(gauge[g], 1, "the body's place, kept by on start");
    g += 1;
    let _x = support::f64_at(&gauge, &mut g);
    let y = support::f64_at(&gauge, &mut g);

    // D1: client code's request reached the handler with its values, its entity
    // found again.
    assert_eq!(aimed, 1, "the request ran once");
    assert_eq!(height, y, "the place's height");
    assert_eq!(row, -2, "the cell's z");

    // D2 and D3, on the viewer's machine.
    let sight = r.mine("patina-drules:sight--client");
    let mut s = 0;
    let seen_wave = support::int_at(&sight, &mut s);
    let reach = support::f64_at(&sight, &mut s);
    let seen_level = support::int_at(&sight, &mut s);
    let sent = support::int_at(&sight, &mut s);
    assert_eq!(
        seen_wave, 5,
        "the realm's board, read on the player's machine"
    );
    assert_eq!(reach, 6.0, "the gauge's setting");
    assert_eq!(seen_level, 3, "the body's gauge, read as another entity's");
    assert_eq!(sent, 1);

    // D2: where the body is drawn on the viewer's machine, every frame: its model's
    // root, near where the server has it.
    let marker = r.mine("patina-drules:marker--client");
    let mut m = 0;
    let frames = support::int_at(&marker, &mut m);
    let drawn = support::f64_at(&marker, &mut m);
    let there = f64::from(support::position(&mut r.server, body).y);
    eprintln!("D2: drawn at y {drawn}, the server's {there}, over {frames} frames");
    assert_eq!(frames, 90, "every frame ran past the read");
    assert!((drawn - there).abs() < 0.5, "drawn {drawn}, there {there}");
    let problems = support::problems(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");
    r.server.shutdown().unwrap();
}
