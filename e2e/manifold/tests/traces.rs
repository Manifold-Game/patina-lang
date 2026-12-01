//! P5 in the engine (dec:1906-1912): the test mod `tests/mods/patina-traces`, a
//! caster on every player's body.
//!
//! - a predicted press traces the aim at the floor as a ray and as a sphere of
//!   0.5 m (`shape: .sphere(0.5m)`): the sphere meets the floor sooner, and the ray's
//!   hit faces up and is a block, on the presser's machine as on the server;
//! - a server press traces a segment down to the floor: its hit faces up, and its
//!   block is the cell whose top the hit's point is on.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-traces";
const CAST: &str = "patina-traces:cast";
const PROBE: &str = "patina-traces:probe";

/// The caster's parts on every player's body.
const PARTS: &[&str] = &["patina-traces:caster", "patina-traces:caster--public"];

struct Rig {
    _session: Session,
    server: Server,
    presser: Presser,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let standins = repo().join("tests/mods/base-standins");
    let mut session = Session::open(&dir, std::slice::from_ref(&standins));
    let caster = session.file("caster.pta");
    session
        .save("caster.pta", &caster)
        .expect("the caster compiles");
    let players = tmp.path().join("patina-e2e-traces");
    player_pack(&players, "patina-e2e-traces", PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&standins)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-traces:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Caster",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    Rig {
        _session: session,
        server,
        presser,
        _tmp: tmp,
    }
}

/// The caster's synced vars, as the presser's machine has them.
#[derive(Debug)]
struct Caster {
    ray: f64,
    ball: f64,
    aim_up: f64,
    up: f64,
    top: f64,
    aim_cells: i64,
    cell: i64,
}

fn caster(presser: &Presser) -> Option<Caster> {
    let bytes = support::presser_part(presser, "patina-traces:caster--public")?;
    let f = |k: usize| f64::from_le_bytes(bytes[8 * k..8 * k + 8].try_into().unwrap());
    let mut at = 40;
    let mut varint = || {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = bytes[at];
            at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    };
    let zig = |v: u64| ((v >> 1) as i64) ^ -((v & 1) as i64);
    let aim_cells = zig(varint());
    let cell = zig(varint());
    Some(Caster {
        ray: f(0),
        ball: f(1),
        aim_up: f(2),
        up: f(3),
        top: f(4),
        aim_cells,
        cell,
    })
}

impl Rig {
    /// Press `key` for one tick, let it go, and wait a while.
    fn press(&mut self, key: &str) {
        self.presser.hold(&[key]).unwrap();
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], 1)
            .unwrap();
        self.presser.idle();
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], 20)
            .unwrap();
    }
}

#[test]
fn an_aim_traced_as_a_sphere_meets_the_floor_sooner_and_a_hit_faces_up() {
    let mut r = rig();
    // Nearly straight down: the eye is 1.6 m over the floor.
    r.presser.look(0.0, -1.4);
    r.press(CAST);
    let c = caster(&r.presser).expect("the caster's synced part");
    assert!(c.ray > 1.0 && c.ray < 3.0, "the ray meets the floor: {c:?}");
    assert!(
        c.ball > 0.3 && c.ball < c.ray - 0.25,
        "a sphere of 0.5 m meets it about half a metre sooner: {c:?}"
    );
    assert!((c.aim_up - 1.0).abs() < 1e-6, "the floor faces up: {c:?}");
    assert_eq!(c.aim_cells, 1, "the ray hit a block: {c:?}");
}

#[test]
fn a_segment_to_the_floor_reads_its_normal_and_its_cell() {
    let mut r = rig();
    r.press(PROBE);
    let c = caster(&r.presser).expect("the caster's synced part");
    assert!((c.up - 1.0).abs() < 1e-6, "the floor faces up: {c:?}");
    assert!(
        (c.top - (c.cell as f64 + 1.0)).abs() < 1e-3,
        "the hit is on the top of its cell: {c:?}"
    );
}
