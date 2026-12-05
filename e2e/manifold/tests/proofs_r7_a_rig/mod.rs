//! The rig of the `proofs_r7_a_*` tests (decision-proofs, unit r7/proofs-4, part A):
//! the test mod `tests/mods/patina-r7-proofs-4-a` built in a temporary folder (more
//! scripts written into it where a test needs them), a development session serving
//! it with a players' pack whose bodies carry the parts a test names, and a predicting
//! player (`manifold-mod-test`'s `Presser`), its server's answers held back
//! [`LATENCY`] ticks, its body's movement predicted on its own machine.
#![allow(dead_code)]

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};

use crate::support::{self, Session, copy_sources, player_pack};

pub const MOD: &str = "patina-r7-proofs-4-a";
pub const PACK: &str = "patina-e2e-r7-proofs-4-a";
/// Latency, in harness steps (ticks), each way a server message waits.
pub const LATENCY: u32 = 6;

pub struct Rig {
    pub session: Session,
    pub server: Server,
    pub presser: Presser,
    /// The presser's connection id.
    pub player: u64,
    /// The presser's body on the server.
    pub body: u64,
    pub tmp: tempfile::TempDir,
}

/// The mod's key `name` (`patina-r7-proofs-4-a:<name>`).
pub fn key(name: &str) -> String {
    format!("{MOD}:{name}")
}

/// The rig: `scripts` written into the mod's copy (a path in it and its text), the
/// bodies carrying the parts of the mod's components `components` (each its marker
/// part and its synced part), `predict` its movement predicted from the start.
pub fn rig(scripts: &[(&str, &str)], components: &[&str], predict: bool) -> Rig {
    rig_built(scripts, components, predict, &[], |dir, deps| {
        Session::open(dir, deps)
    })
}

/// [`rig`], with `pack` more files of the players' pack (a path in it and its text),
/// the mod's folder (`dir`) opened by `open`, with the folders `deps` its scripts may
/// name.
pub fn rig_built(
    scripts: &[(&str, &str)],
    components: &[&str],
    predict: bool,
    pack: &[(&str, &str)],
    open: impl FnOnce(&std::path::Path, &[std::path::PathBuf]) -> Session,
) -> Rig {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    for (name, text) in scripts {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let deps = support::standins_and_base(&[]);
    let mut session = open(&dir, &deps);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let players = tmp.path().join(PACK);
    // A component's marker part and its synced part; an entry written out whole
    // (`"key": (…)`) as it is.
    let parts: Vec<String> = components
        .iter()
        .flat_map(|c| {
            if c.starts_with('"') {
                vec![c.to_string()]
            } else {
                vec![key(c), format!("{}--public", key(c))]
            }
        })
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    player_pack(&players, PACK, &parts, true);
    for (rel, text) in pack {
        support::write(&players, rel, text);
    }
    let mut test = ModTest::at(&dir);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: true,
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("its body");
    if predict {
        presser.predict_from_now().unwrap();
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 10)
            .unwrap();
    }
    presser.take_cues();
    Rig {
        session,
        server,
        presser,
        player,
        body,
        tmp,
    }
}

impl Rig {
    /// Step `n` ticks, the presser's input ticks with them.
    pub fn step(&mut self, n: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], n)
            .unwrap();
    }

    /// Step until the presser has no reaction waiting for its answer: the steps it
    /// took and the cues the answers stopped.
    pub fn until_answered(&mut self) -> (u32, Vec<u64>) {
        let mut stopped = Vec::new();
        for n in 1..300 {
            self.step(1);
            stopped.extend(self.presser.take_cues().stopped);
            if self.presser.ledger_len() == 0 {
                return (n, stopped);
            }
        }
        panic!("no answer: {:?}", support::notices(&mut self.server));
    }

    /// The bytes of the mod's component `name`'s synced part on the presser's body,
    /// as its own machine shows them.
    pub fn shown(&self, name: &str) -> Vec<u8> {
        let k = format!("{}--public", key(name));
        self.presser
            .shown(&k)
            .unwrap_or_else(|| panic!("the presser's machine shows no `{k}`"))
    }

    /// The bytes of the mod's component `name`'s synced part on the presser's body,
    /// as the server holds them.
    pub fn held(&mut self, name: &str) -> Vec<u8> {
        support::part(
            &mut self.server,
            self.body,
            &format!("{}--public", key(name)),
        )
    }

    /// The server's script problems as the feed words them.
    pub fn notices(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }
}

/// An optional `Vec3` (a postcard option of three `f64`s) at `at`.
pub fn vec3_option(b: &[u8], at: &mut usize) -> Option<[f64; 3]> {
    let tag = b[*at];
    *at += 1;
    (tag == 1).then(|| {
        [
            support::f64_at(b, at),
            support::f64_at(b, at),
            support::f64_at(b, at),
        ]
    })
}
