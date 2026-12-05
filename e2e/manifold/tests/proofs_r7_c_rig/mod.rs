//! The rig of the `proofs_r7_c_*` tests (decision-proofs, unit r7/proofs-4, fork C):
//! mods written into a temporary folder (each `patina-r7-proofs-4-c…`), built by the
//! driver, served in a development session with a players' pack, and read back.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use manifold_mod_test::{Booted, Client, ModTest, ServeOptions, Server};

use crate::support::{self, Session, player_pack, write};

/// The players' pack every rig serves: a body with a bag, a floor, and `holder`, a saved thing
/// with a position and nothing else, which another mod's data may add to.
pub const PLAYERS: &str = "patina-r7-proofs-4-c-players";

/// A mod `id` in `dir`: its `mod.toml` (`deps`, the `[deps]` lines; `assets`, whether
/// it has an `assets/` folder) and, unless `script` is empty, `scripts/main.pta`. With
/// no script it is a data pack.
pub fn a_mod(dir: &Path, id: &str, version: &str, deps: &str, script: &str, assets: bool) {
    let code = if script.is_empty() {
        "kind = \"data-pack\"\n".to_string()
    } else {
        format!(
            "kind = \"game-module\"\nwasm = \"{}.component.wasm\"\n",
            id.replace('-', "_")
        )
    };
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{id}\"
name = \"{id}\"
display_name = \"{id}\"
version = \"{version}\"
sdk = \"0.2\"
side = \"both\"
{code}data_format = 1
{}
[deps]
{deps}
{}",
            if assets {
                "\n[assets]\ndir = \"assets\"\n"
            } else {
                ""
            },
            if script.is_empty() {
                ""
            } else {
                "[runtime]\nmemory = \"scratch\"\n"
            }
        ),
    );
    if !script.is_empty() {
        write(dir, "scripts/main.pta", script);
    }
}

/// Build `dir` against `with`, as `patina watch` builds; the build's errors fail
/// the test.
pub fn build(dir: &Path, with: &[PathBuf]) -> Session {
    let mut s = Session::open(dir, with);
    s.build()
        .unwrap_or_else(|e| panic!("{} builds: {e:#?}", dir.display()));
    s
}

/// The players' pack in `tmp`, with `holder` and a `rig` whose components are
/// `components` (bare keys at their declared values).
pub fn players(tmp: &Path, components: &[&str]) -> PathBuf {
    let dir = tmp.join(PLAYERS);
    let bag = format!("\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")");
    player_pack(&dir, PLAYERS, &[bag.as_str()], true);
    write(
        &dir,
        "data/container_layouts/bag.ron",
        &format!(
            "[
    ContainerLayout(
        id: \"{PLAYERS}:bag\",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([(principal: Owner, allow: [View, Deposit, Withdraw, Manage])]),
        sections: [Section(name: \"bag\", topology: List(6))],
        aliases: {{}},
    ),
]
"
        ),
    );
    write(
        &dir,
        "data/archetypes/holder.ron",
        &format!(
            "Archetype(id: \"{PLAYERS}:holder\", persistence: Saved,\n    components: {{\n        \"manifold-sim:position\": (),\n    }})\n"
        ),
    );
    let mut parts = String::from("        \"manifold-sim:position\": (),\n");
    for c in components {
        parts.push_str(&format!("        \"{c}\": (),\n"));
    }
    write(
        &dir,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PLAYERS}:rig\", persistence: External,\n    components: {{\n{parts}    }})\n"
        ),
    );
    dir
}

/// Boot `mods` (the first is the mod under test) with the players' pack `players`.
/// With no mods, the pack alone.
pub fn boot(mods: &[&Path], players: &Path) -> Result<Booted, String> {
    let test = match mods.split_first() {
        None => ModTest::at(players),
        Some((first, rest)) => {
            let mut test = ModTest::at(first);
            for m in rest {
                test = test.with_dev_mod(m);
            }
            test.with_dev_mod(players)
        }
    };
    test.boot().map_err(|e| format!("{e:?} {e}"))
}

/// A served world, ada in it.
pub struct World {
    pub server: Server,
    pub ada: Client,
    pub body: u64,
    pub at: glam::Vec3,
}

/// Serve `booted` in a development session saving in `saves` (none: a throwaway
/// world), ada joined.
pub fn serve(booted: Booted, saves: Option<&Path>, players: &str) -> World {
    let mut options = ServeOptions::default()
        .development()
        .fill_block(format!("{players}:floor"));
    if let Some(s) = saves {
        options = options.saves_in(s.to_path_buf());
    }
    let mut server = booted.serve_with(options).expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let at = support::position(&mut server, body);
    World {
        server,
        ada,
        body,
        at,
    }
}

impl World {
    pub fn step(&mut self, ticks: u32) {
        self.server.step_with(&mut [&mut self.ada], ticks).unwrap();
    }

    pub fn rate(&mut self) -> u32 {
        support::tick_rate(&mut self.server)
    }

    /// Step `secs` seconds of ticks.
    pub fn play(&mut self, secs: f32) {
        let ticks = (secs * self.rate() as f32).round() as u32;
        self.step(ticks);
    }

    /// Spawn archetype `key` `dx` metres beside ada.
    pub fn spawn(&mut self, key: &str, dx: f32) -> u64 {
        let at = self.at + glam::Vec3::new(dx, 0.0, 2.0);
        let e = support::spawn(&mut self.server, key, at);
        self.step(2);
        e
    }

    /// Ada uses `target`, and two ticks pass.
    pub fn use_on(&mut self, target: u64) {
        support::use_entity(&mut self.server, self.body, target);
        self.step(2);
    }

    /// The ints of part `key` on `entity`; `None` when it carries none.
    pub fn ints(&mut self, entity: u64, key: &str) -> Option<Vec<i64>> {
        support::part_or_none(&mut self.server, entity, key).map(|b| support::ints(&b))
    }

    pub fn notices(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }

    pub fn no_problems(&mut self) {
        let n = self.notices();
        assert!(n.is_empty(), "no script problems: {n:#?}");
    }

    /// The server's warnings and errors, as its log has them.
    pub fn warnings(&mut self) -> Vec<String> {
        self.server
            .warnings()
            .iter()
            .map(|r| r.message.clone())
            .collect()
    }

    /// The entity whose lasting id is `id`, once its chunk has loaded it.
    pub fn by_id(&mut self, id: u64) -> Option<u64> {
        self.by_id_within(id, 400)
    }

    /// [`Self::by_id`], waiting at most `ticks`.
    pub fn by_id_within(&mut self, id: u64, ticks: u32) -> Option<u64> {
        for _ in 0..ticks {
            let found = self
                .server
                .with_world(move |world| {
                    manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
                })
                .unwrap();
            if found.is_some() {
                return found;
            }
            self.step(1);
        }
        None
    }

    /// Ada leaves and the server saves its world and stops.
    pub fn stop(self) {
        let World { server, ada, .. } = self;
        ada.leave();
        server.shutdown().unwrap();
    }
}
