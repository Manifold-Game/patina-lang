//! The rig of the `proofs_r7_b_*` tests (decision-proofs, unit r7/proofs-4, part b):
//! small mods written into a temporary folder by each test (their ids all start
//! `patina-r7-proofs-4-b`), built in the order given (each against the mods built
//! before it), served in a development session with a players' pack whose archetypes
//! the test names, and one player joined.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};

use crate::support::{self, Session, player_pack, write};

/// The players' pack: the players' body, a floor, and the tests' archetypes.
pub const PACK: &str = "patina-r7-proofs-4-b-things";

/// A Patina mod: its id, its `[deps]` lines, more of its `mod.toml` (`[permissions]`,
/// `[assets]`), and its one script.
pub struct Mod<'a> {
    pub id: &'a str,
    pub deps: &'a [&'a str],
    pub toml: &'a str,
    pub script: &'a str,
    /// More files of the mod: a path in its folder and its text.
    pub files: &'a [(&'a str, &'a str)],
}

/// Write `m` into `dir`.
pub fn write_mod(dir: &Path, m: &Mod<'_>) {
    // A bare id is `^0.1`; an entry with `=` is written as given.
    let deps: String = m
        .deps
        .iter()
        .map(|d| {
            if d.contains('=') {
                format!("{d}\n")
            } else {
                format!("{d} = \"^0.1\"\n")
            }
        })
        .collect();
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{id}\"
name = \"{id}\"
display_name = \"{id}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{file}.component.wasm\"
data_format = 1

[deps]
{deps}
[runtime]
memory = \"scratch\"
{toml}",
            id = m.id,
            file = m.id.replace('-', "_"),
            toml = m.toml,
        ),
    );
    write(dir, "scripts/main.pta", m.script);
    for (rel, text) in m.files {
        write(dir, rel, text);
    }
}

pub struct Rig {
    pub server: Server,
    pub player: Client,
    pub body: u64,
    pub at: glam::Vec3,
    pub tmp: tempfile::TempDir,
    /// Each mod's folder, as given.
    pub dirs: Vec<PathBuf>,
}

/// The archetype `name` of the pack, carrying `parts` (full keys, each at its declared
/// values) beside a position.
pub fn archetype(name: &str, parts: &[&str]) -> (String, String) {
    let listed: String = parts
        .iter()
        .map(|p| format!("        \"{p}\": (),\n"))
        .collect();
    (
        format!("data/archetypes/{name}.ron"),
        format!(
            "Archetype(id: \"{PACK}:{name}\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
{listed}    }})
"
        ),
    )
}

/// Write the mods, build each against those before it and `with` (more folders, such
/// as base packs), run `between` on the folders (a mod's `mod.toml` changed after its
/// build, say), and serve them all with the pack (its `archetypes`) and `with`.
pub fn rig_between(
    mods: &[Mod<'_>],
    with: &[PathBuf],
    archetypes: &[(String, String)],
    between: impl FnOnce(&Path),
) -> Rig {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for m in mods {
        let dir = tmp.path().join(m.id);
        write_mod(&dir, m);
        let mut against: Vec<PathBuf> = with.to_vec();
        against.extend(dirs.iter().cloned());
        Session::open(&dir, &against)
            .build()
            .unwrap_or_else(|e| panic!("{} builds: {e:#?}", m.id));
        dirs.push(dir);
    }
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    for (rel, text) in archetypes {
        write(&pack, rel, text);
    }
    between(tmp.path());
    let mut test = ModTest::at(&dirs[0]);
    for d in with.iter().chain(dirs[1..].iter()) {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&pack).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut player = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = player
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut player], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step_with(&mut [&mut player], 10).unwrap();
    let at = support::position(&mut server, body);
    Rig {
        server,
        player,
        body,
        at,
        tmp,
        dirs,
    }
}

pub fn rig(mods: &[Mod<'_>], with: &[PathBuf], archetypes: &[(String, String)]) -> Rig {
    rig_between(mods, with, archetypes, |_| {})
}

impl Rig {
    /// Step `n` ticks, the player's messages handled.
    pub fn ticks(&mut self, n: u32) {
        self.server.step_with(&mut [&mut self.player], n).unwrap();
    }

    /// Spawn the pack's archetype `name` `dx` metres east of the player.
    pub fn spawn(&mut self, name: &str, dx: f32) -> u64 {
        let at = self.at + glam::Vec3::new(dx, 0.0, 0.0);
        support::spawn(&mut self.server, &format!("{PACK}:{name}"), at)
    }

    /// The player uses `entity`, and four ticks pass.
    pub fn use_on(&mut self, entity: u64) {
        support::use_entity(&mut self.server, self.body, entity);
        self.ticks(4);
    }

    /// The ints of part `key` (a full key) on `entity`.
    pub fn ints(&mut self, entity: u64, key: &str) -> Vec<i64> {
        support::ints(&support::part(&mut self.server, entity, key))
    }

    pub fn problems(&mut self) -> Vec<manifold_wasm_host_core::diagnostics::ScriptProblem> {
        support::problems(&mut self.server)
    }

    pub fn notices(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }

    /// How many times each handler system of `module` ran: its cost ledger's rows.
    pub fn runs(&mut self, module: &str) -> Vec<(String, u64)> {
        let module = module.to_string();
        self.server
            .with_world(move |world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                    .entries(Some(&module))
                    .into_iter()
                    .map(|r| (r.name.to_string(), r.stats.calls))
                    .collect()
            })
            .unwrap()
    }
}
