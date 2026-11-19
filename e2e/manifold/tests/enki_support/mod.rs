//! Rung 16: a compiled Patina brush mod beside Enki, the world editor, on the linked
//! engine. Enki is the `enki` link beside `engine` (its integration worktree); its
//! component is built here with the linked engine's own cargo-mod, once a run, into
//! this suite's target folder. The brush mod is built by the driver, as
//! `patina build` builds it, its `[[extends]]` the driver's own.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};

use enki::brushes::BrushRef;
use enki::protocol::{BrushBegin, BrushMsg, DEFAULT_SPACE, EditMsg, PROTOCOL, ScriptReply};
use enki_brush_api::OptionValues;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};

use crate::support::{Session, player_pack, repo, write};

/// The brush mod's id.
pub const MOD: &str = "patina-brushes";
/// The block pack standing in for the base library's blocks the brushes name.
pub const BLOCKS: &str = "base-strata";
/// The players' pack, whose floor fills the world.
pub const PLAYERS: &str = "patina-e2e-player";

/// The `enki` link: Enki's checkout. Without it the test fails, saying so.
pub fn enki() -> PathBuf {
    let dir = repo().join("enki");
    assert!(
        dir.join("enki/mod.toml").exists(),
        "no Enki at {}: link Enki's integration worktree at enki/ beside engine/ (rung 16)",
        dir.display()
    );
    dir
}

/// Where this suite builds what its tests run besides themselves.
fn target() -> PathBuf {
    repo().join("e2e/manifold/target/rung16")
}

fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}

/// The linked engine's cargo-mod, built from the engine's own lock.
fn cargo_mod() -> PathBuf {
    let dir = target().join("tools");
    let out = Command::new(cargo())
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "cargo-mod",
            "--bin",
            "cargo-mod",
        ])
        .arg("--manifest-path")
        .arg(repo().join("engine/Cargo.toml"))
        .env("CARGO_TARGET_DIR", &dir)
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "the engine's cargo-mod didn't build:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    dir.join(format!("release/cargo-mod{}", std::env::consts::EXE_SUFFIX))
}

/// Enki's mod folder, its component built (once a run) by the linked engine's
/// cargo-mod at Enki's own `local-release` profile. Enki's `.cargo/config.toml`
/// points its engine dependencies at the same engine.
pub fn built_enki() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let enki = enki();
            let cargo_mod = cargo_mod();
            let out = Command::new(&cargo_mod)
                .args(["mod", "build", "--profile", "local-release", "--manifest"])
                .arg("enki/mod.toml")
                .current_dir(&enki)
                .env("CARGO_TARGET_DIR", target().join("enki"))
                .output()
                .expect("cargo-mod runs");
            assert!(
                out.status.success(),
                "Enki's component didn't build:\n{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            enki.join("enki")
        })
        .clone()
}

/// The blocks the brushes paint with, under the base library's keys (a `base-<name>`
/// pack may declare them, as `tests/mods/base-standins` does).
pub fn blocks_pack(dir: &Path) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]\nid = \"{BLOCKS}\"\nname = \"{BLOCKS}\"\ndisplay_name = \"{BLOCKS}\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"data-pack\"\ndata_format = 1\nnamespace = \"base\"\n\n[assets]\ndir = \"assets\"\n"
        ),
    );
    let mut list = Vec::new();
    for name in ["stone", "sandstone", "red_sandstone"] {
        write(
            dir,
            &format!("assets/blocks/{name}.ron"),
            &format!(
                "Block(name: \"base:{name}\", is_solid: true, render_pass: Opaque,\n    textures: All(\"base:block/{name}\"))\n"
            ),
        );
        list.push(format!("\"blocks/{name}.ron\""));
    }
    write(
        dir,
        "data/declarations/blocks.ron",
        &format!("[{}]\n", list.join(", ")),
    );
}

/// A brush that writes, at every target that isn't air, a band drawn from the
/// stroke's seed and the place: seeded, so its preview is its stroke only at the
/// stroke's seed.
pub const SPECKLE: &str = "brush Speckle {
    let bands: [Block] = [@base:stone, @base:sandstone, @base:red_sandstone]

    fn cell(at: BlockPos, now: Block) -> Block? {
        if now == @manifold:air { return none }
        return random(from: bands)
    }
}
";

/// A brush whose code fails at its third line's `%` by zero, at every target.
pub const BROKEN: &str = "brush Broken {
    let thickness: 1..8 = 3
    fn cell(at: BlockPos, now: Block) -> Block? {
        if at.y % (thickness - thickness) == 0 { return none }
        return none
    }
}
";

/// A brush that works `work` steps a target and writes nothing: a stroke of enough
/// targets at a high `work` costs more than its call's grant.
pub const TOIL: &str = "brush Toil {
    let work: 1..100000 = 1
    fn cell(at: BlockPos, now: Block) -> Block? {
        var sum = 0
        for n in 1..work {
            sum = sum + n % 7
        }
        if sum < 0 { return now }
        return none
    }
}
";

/// The brush mod's folder, built: `strata.pta` from the examples beside the
/// brushes above. Its `mod.toml` is written without `[[extends]]`: the driver adds
/// it.
pub fn brush_mod(dir: &Path, blocks: &Path) -> Session {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]\nid = \"{MOD}\"\nname = \"{MOD}\"\ndisplay_name = \"{MOD}\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"patina_brushes.component.wasm\"\n\n[deps]\n{BLOCKS} = \"^0.1\"\n\n[runtime]\nmemory = \"scratch\"\n"
        ),
    );
    // No `assets.txt`: the engine's air, which a brush compares with, is known from
    // the engine's content list.
    write(
        dir,
        "scripts/strata.pta",
        &std::fs::read_to_string(repo().join("examples/scripts/10-scatter-brush/strata.pta"))
            .unwrap(),
    );
    write(dir, "scripts/speckle.pta", SPECKLE);
    write(dir, "scripts/broken.pta", BROKEN);
    write(dir, "scripts/toil.pta", TOIL);
    let mut session = Session::open(dir, &[blocks.to_path_buf()]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the brush mod builds: {e:#?}"));
    session
}

/// A server with Enki, the brush mod, its blocks and the players' pack, and a
/// player who may use Enki, with Enki's `hello` said.
pub struct Rig {
    pub server: Server,
    pub client: Client,
    /// Enki's channels: `edit`, `brush` and `script_reply`.
    pub edit: u16,
    pub brush: u16,
    pub reply: u16,
    /// The folders of the session's mods, as a client loads its copy of them.
    pub dirs: Vec<PathBuf>,
    /// The top of the floor at x = 0, z = 0.
    pub top: i32,
    pub _tmp: tempfile::TempDir,
}

pub fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let blocks = tmp.path().join(BLOCKS);
    blocks_pack(&blocks);
    let players = tmp.path().join(PLAYERS);
    player_pack(&players, PLAYERS, &[], true);
    let brushes = tmp.path().join(MOD);
    brush_mod(&brushes, &blocks);
    let enki = built_enki();
    let booted = ModTest::at(&enki)
        .with_dev_mod(&brushes)
        .with_dev_mod(&blocks)
        .with_dev_mod(&players)
        .boot()
        .expect("Enki, the brush mod and the packs boot");
    let mut server = booted
        .serve_with(ServeOptions::default().fill_block(format!("{PLAYERS}:floor")))
        .expect("a server");
    let mut client = server.join("builder").expect("a player joins");
    server.step_with(&mut [&mut client], 10).unwrap();
    let player = client.player_id().expect("a player id");
    // Enki's nodes and the engine's it lends: the local host holds them all.
    server
        .with_world(move |w| {
            w.resource_mut::<manifold_server_state::ConnectionPermission>()
                .set_overrides(
                    player,
                    ["enki.use", "enki.editor", "build.edit", "build.load-chunks"]
                        .map(String::from)
                        .to_vec(),
                    Vec::new(),
                )
        })
        .unwrap();
    let channel = |server: &mut Server, name: &str| {
        server
            .mod_channel("enki", name)
            .unwrap()
            .unwrap_or_else(|| panic!("Enki declares its `{name}` channel"))
    };
    let edit = channel(&mut server, "edit");
    let brush = channel(&mut server, "brush");
    let reply = channel(&mut server, "script_reply");
    client.send_mod(
        edit,
        postcard::to_allocvec(&EditMsg::Hello { protocol: PROTOCOL }).unwrap(),
    );
    server.step_with(&mut [&mut client], 20).unwrap();
    let floor = format!("{PLAYERS}:floor");
    let top = (-64..64)
        .rev()
        .find(|y| server.block_at([0, *y, 0]).unwrap().as_deref() == Some(floor.as_str()))
        .expect("the world is floor somewhere under x = 0, z = 0");
    Rig {
        server,
        client,
        edit,
        brush,
        reply,
        dirs: vec![enki, brushes, blocks, players],
        top,
        _tmp: tmp,
    }
}

/// A brush of the brush mod, by its local id (`strata`).
pub fn brush_ref(local: &str) -> BrushRef {
    BrushRef {
        mod_id: MOD.into(),
        id: format!("{MOD}:{local}"),
    }
}

impl Rig {
    /// A stroke of one sphere dab: sent as Enki's client half sends one, and the
    /// server's last word on it (`Committed` or `Rejected`).
    pub fn stroke(
        &mut self,
        stroke: u64,
        brush: &str,
        at: [i32; 3],
        radius: u16,
        seed: u64,
        options: OptionValues,
    ) -> ScriptReply {
        let begin = BrushBegin {
            stroke,
            brush: brush_ref(brush),
            space: DEFAULT_SPACE,
            options,
            shape: enki_script::stroke::BrushShape::Sphere,
            radius,
            mask: None,
            seed,
            once_at: None,
        };
        for msg in [
            BrushMsg::Begin(begin),
            BrushMsg::Dabs {
                stroke,
                dabs: vec![at],
            },
            BrushMsg::End { stroke },
        ] {
            self.client
                .send_mod(self.brush, postcard::to_allocvec(&msg).unwrap());
        }
        for _ in 0..600 {
            self.server.step_with(&mut [&mut self.client], 1).unwrap();
            if let Some(last) = self.replies().into_iter().find(|r| match r {
                ScriptReply::Committed { stroke: s, .. }
                | ScriptReply::Rejected { stroke: s, .. } => *s == stroke,
                _ => false,
            }) {
                return last;
            }
        }
        panic!(
            "stroke {stroke} had no last word in 600 ticks: {:?}",
            self.replies()
        );
    }

    /// Every reply Enki sent the player, oldest first.
    pub fn replies(&self) -> Vec<ScriptReply> {
        self.client
            .mod_messages_on(self.reply)
            .map(|b| postcard::from_bytes(b).expect("a script reply"))
            .collect()
    }

    /// Undo the player's last Enki edit.
    pub fn undo(&mut self) {
        self.client.send_mod(
            self.edit,
            postcard::to_allocvec(&EditMsg::Undo { req: 7 }).unwrap(),
        );
        self.server.step_with(&mut [&mut self.client], 40).unwrap();
    }

    /// The labels of the block transactions committed so far.
    pub fn commits(&mut self) -> Vec<String> {
        self.server
            .read_world(|w| {
                if !w.contains_resource::<manifold_server_state::transaction::TxnCommitLog>() {
                    return Vec::new();
                }
                w.resource::<manifold_server_state::transaction::TxnCommitLog>()
                    .since(0)
                    .map(|c| c.label.clone())
                    .collect()
            })
            .unwrap()
    }

    /// The blocks of the box `min..=max`, by place.
    pub fn cells(&mut self, min: [i32; 3], max: [i32; 3]) -> Vec<([i32; 3], String)> {
        let mut out = Vec::new();
        for x in min[0]..=max[0] {
            for y in min[1]..=max[1] {
                for z in min[2]..=max[2] {
                    let b = self.server.block_at([x, y, z]).unwrap().unwrap_or_default();
                    out.push(([x, y, z], b));
                }
            }
        }
        out
    }

    /// The server's block registry.
    pub fn registry(&mut self) -> Arc<manifold_world::BlockRegistry> {
        self.server
            .read_world(|w| w.resource::<Arc<manifold_world::BlockRegistry>>().clone())
            .unwrap()
    }

    /// Chunk `chunk`'s cell values as the server holds them (x fastest, then y,
    /// then z), or `None` when it isn't resident: what a brush host reads.
    pub fn chunk_values(&mut self, chunk: [i32; 3]) -> Option<Vec<u32>> {
        self.server
            .read_world(move |w| {
                use manifold_world::chunk::{BlockPos, CHUNK_SIZE};
                let edge = CHUNK_SIZE as i32;
                let spaces = w.resource::<manifold_world::WorldSpaces>();
                let space = spaces.space(manifold_world::WorldSpaceId::DEFAULT)?;
                let min = BlockPos::new(chunk[0] * edge, chunk[1] * edge, chunk[2] * edge);
                let max = BlockPos::new(min.x + edge - 1, min.y + edge - 1, min.z + edge - 1);
                let read = manifold_world::region_read::read_region(space, min, max, 4, 0).ok()?;
                if !read.missing.is_empty() {
                    return None;
                }
                Some(
                    read.values
                        .chunks_exact(4)
                        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .collect(),
                )
            })
            .unwrap()
    }
}
