//! Rung 16: a compiled Patina brush mod beside Enki, the world editor, on the linked
//! engine. Enki is the `enki` link beside `engine` (its integration worktree); its
//! component is built here with the linked engine's own cargo-mod, once a run, into
//! this suite's target folder. The brush mod is built by the driver, as
//! `patina build` builds it, its `[[extends]]` the driver's own.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use enki::brushes::{
    BrushHost, BrushRef, BrushRow, BrushRun, Called, Catalogue, LaneFold, StrokeBlocks,
};
use enki::protocol::{
    BrushBegin, BrushCost, BrushMsg, DEFAULT_SPACE, EditMsg, PROTOCOL, ScriptReply,
};
use enki_brush_api::OptionValues;
use manifold_mod_substrate::extensions as guest;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use manifold_wasm_host_core::extensions::{ExtensionsHub, KernelError, KernelReply};
use manifold_wasm_host_core::jobs::{
    JobExecutor, JobLanesShared, JobModule, JobOutcomeExt, JobPriority, JobsHub, KernelJobSpec,
};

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
            // Without the patch Enki's component is built against the engine its
            // manifests pin, and this engine refuses it when a payload's shape
            // differs between the two (`trace-hits` did on 2026-12-04).
            let config =
                std::fs::read_to_string(enki.join(".cargo/config.toml")).unwrap_or_default();
            assert!(
                config
                    .lines()
                    .any(|l| l.trim() == "[patch.\"https://github.com/Manifold-Game/manifold\"]"),
                "Enki's .cargo/config.toml at {} doesn't point its engine dependencies at a \
                 checkout, so its component would be built against its pinned engine: in Enki's \
                 checkout run `python3 scripts/engine-local-patch.py --engine <the linked \
                 engine> --write` (rung 16)",
                enki.display()
            );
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
    for name in [
        "stone",
        "sandstone",
        "red_sandstone",
        "grass",
        "oak_log",
        "leaves",
    ] {
        write(
            dir,
            &format!("assets/blocks/{name}.ron"),
            &format!(
                "Block(name: \"base:{name}\", is_solid: true, render_pass: Opaque,\n    textures: All(\"base:block/{name}\"))\n"
            ),
        );
        list.push(format!("\"blocks/{name}.ron\""));
    }
    // Water: not solid, and a liquid (the trait `scatter_trees.pta` asks of a block).
    write(
        dir,
        "assets/blocks/water.ron",
        "Block(name: \"base:water\", is_solid: false, render_pass: Opaque,\n    textures: All(\"base:block/water\"), traits: { \"base:liquid\": true })\n",
    );
    list.push("\"blocks/water.ron\"".to_string());
    write(
        dir,
        "data/block_traits/liquid.ron",
        "Trait(id: \"base:liquid\", kind: Membership)\n",
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        &format!("[{}]\n", list.join(", ")),
    );
}

/// The blueprints' pack: `game:oak_small`, `game:oak_tall` and `game:birch`, the
/// trees `scatter_trees.pta` names, shipped as Enki's blueprint files under its
/// `enki:blueprints` point (K2). Each a trunk of logs and a leaf on top, anchored
/// one under its trunk: placed at the ground's top block, it stands on it.
pub const TREES: &str = "game";

pub fn trees_pack(dir: &Path) {
    let trees = [("oak_small", 3), ("oak_tall", 5), ("birch", 4)];
    let mut data = Vec::new();
    for (name, logs) in trees {
        let mut volume = enki_core::volume::BlockVolume::builder([1, logs + 1, 1]);
        for y in 0..logs {
            volume.set([0, y, 0], "base:oak_log");
        }
        volume.set([0, logs, 0], "base:leaves");
        let volume = volume.origin([0, -1, 0]).build();
        let header = enki_core::blueprint::BlueprintHeader::for_volume(
            &volume,
            [7; 16],
            name,
            ([0; 16], "rung 16".into()),
            0,
            "rung 16",
        );
        let path = dir.join(format!("assets/blueprints/{name}.mblu"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            enki_core::blueprint::Blueprint::new(header, volume).encode(),
        )
        .unwrap();
        data.push(format!("\"assets/blueprints/{name}.mblu\""));
    }
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]\nid = \"{TREES}\"\nname = \"{TREES}\"\ndisplay_name = \"{TREES}\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"data-pack\"\n\n[assets]\ndir = \"assets\"\n\n[[extends]]\npoint = \"enki:blueprints\"\nversion = \"^1\"\ndata = [{}]\n",
            data.join(", ")
        ),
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

/// A brush that works `work` steps a target: a stroke of enough targets at a high
/// `work` costs more than its call's grant. At the lightest it writes stone, so a
/// stroke of it commits.
pub const TOIL: &str = "brush Toil {
    let work: 1..100000 = 1
    fn cell(at: BlockPos, now: Block) -> Block? {
        var sum = 0
        for n in 1..work {
            sum = sum + n % 7
        }
        if work == 1 { return @base:stone }
        if sum < 0 { return now }
        return none
    }
}
";

/// A brush with its own mask [E3; brush-mask]: it turns stone and sandstone to water,
/// and its mask leaves every other block (red sandstone, air, the floor) as it is.
pub const GLAZE: &str = "brush Glaze {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return @base:water
    }

    fn mask(at: BlockPos, now: Block) -> bool {
        return now == @base:stone || now == @base:sandstone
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
    write(
        dir,
        "scripts/scatter_trees.pta",
        &std::fs::read_to_string(
            repo().join("examples/scripts/10-scatter-brush/scatter_trees.pta"),
        )
        .unwrap(),
    );
    // The blueprints another mod ships, which the compiler has no data for; the
    // trait is the blocks pack's (`data/block_traits/`).
    write(
        dir,
        "assets.txt",
        "blueprint game:oak_small\nblueprint game:oak_tall\nblueprint game:birch\n",
    );
    write(dir, "scripts/speckle.pta", SPECKLE);
    write(dir, "scripts/broken.pta", BROKEN);
    write(dir, "scripts/toil.pta", TOIL);
    write(dir, "scripts/glaze.pta", GLAZE);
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
    let trees = tmp.path().join(TREES);
    trees_pack(&trees);
    let enki = built_enki();
    let booted = ModTest::at(&enki)
        .with_dev_mod(&brushes)
        .with_dev_mod(&blocks)
        .with_dev_mod(&trees)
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
        dirs: vec![enki, brushes, blocks, trees, players],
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
        self.stroke_masked(stroke, brush, at, radius, seed, options, None)
    }

    /// [`Self::stroke`] under the player's tool mask `mask` (A's text syntax), which
    /// Enki applies to the stroke's targets before the brush sees them.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_masked(
        &mut self,
        stroke: u64,
        brush: &str,
        at: [i32; 3],
        radius: u16,
        seed: u64,
        options: OptionValues,
        mask: Option<&str>,
    ) -> ScriptReply {
        let begin = BrushBegin {
            stroke,
            brush: brush_ref(brush),
            space: DEFAULT_SPACE,
            options,
            shape: enki_script::stroke::BrushShape::Sphere,
            radius,
            mask: mask.map(str::to_string),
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

/// The client's copy of the session's mods, loaded as the native host loads one:
/// a local mod on the trusted engine, or (`sandboxed`) a delivered one on the
/// game-module sandbox, its kernels metered (engine E2).
pub struct ClientSide {
    pub orch: manifold_wasm_host::ModOrchestrator,
    _dirs: [tempfile::TempDir; 2],
}

impl ClientSide {
    pub fn load(rig: &mut Rig, sandboxed: bool) -> ClientSide {
        use manifold_wasm_host::WasmtimeOrchestratorLoad;
        let dev = manifold_modloader::dev_mods::DevModDirs::new(rig.dirs.clone(), None)
            .load()
            .unwrap();
        let empty = tempfile::tempdir().unwrap();
        let local = manifold_wasm_host::resolve_local_modules(
            &[],
            empty.path(),
            &dev,
            &manifold_modloader::PreviewOptIn::none(),
            &manifold_modloader::ConsentPolicy::ApprovedByInstall,
        )
        .unwrap();
        let wasm = if sandboxed {
            manifold_wasm_host::WasmHostEngine::new_game_module_sandboxed()
        } else {
            manifold_wasm_host::WasmHostEngine::new()
        }
        .unwrap();
        let mods = tempfile::tempdir().unwrap();
        let engine = rig.server.engine();
        let orch = manifold_wasm_host::ModOrchestrator::load_client_set(
            &wasm,
            &local.set,
            mods.path(),
            manifold_client_state::bridged_specs::combined_client_bridged_registry(engine),
            engine.bridged_component_registry(),
            None,
        )
        .expect("the client side loads");
        ClientSide {
            orch,
            _dirs: [empty, mods],
        }
    }

    pub fn hub(&self) -> &manifold_wasm_host_core::extensions::ExtensionsHub {
        self.orch
            .extensions
            .as_ref()
            .expect("the client's extension hub")
    }

    fn providers(&self, point: &str) -> Vec<manifold_mod_substrate::extensions::ProviderInfo> {
        self.hub()
            .providers(point)
            .into_iter()
            .map(|p| manifold_mod_substrate::extensions::ProviderInfo {
                mod_id: p.mod_id.clone(),
                version: p.version.clone(),
                describe: p.describe.clone(),
                data: p.data.clone(),
            })
            .collect()
    }

    /// The brush's row of Enki's catalogue, as the client lists it.
    pub fn row(&self, brush: &str) -> BrushRow {
        Catalogue::of(self.providers(enki_brush_api::wire::POINT))
            .find(&brush_ref(brush))
            .unwrap_or_else(|| panic!("the client lists {brush}"))
            .clone()
    }

    /// The blueprints the session's mods ship, as the client lists them.
    pub fn blueprints(&self) -> enki::mod_blueprints::ModBlueprints {
        enki::mod_blueprints::ModBlueprints::of(self.providers(enki::mod_blueprints::POINT))
    }
}

/// What Enki's client half reads of the world for one dab: the chunks around it as
/// the server holds them, the block model, and the block tables (Enki's halves
/// rebuild them from the host's registry and tables snapshots).
pub struct ClientWorld {
    pub chunks: BTreeMap<[i32; 3], Option<Vec<u32>>>,
    pub model: Arc<manifold_block_model::BlockModel>,
    pub tables: enki_core::mask::ModTables,
    pub registry: Arc<manifold_world::BlockRegistry>,
}

impl Rig {
    /// The world before a stroke of one dab of `radius` at `at`, as the client
    /// holds it.
    pub fn client_world(&mut self, at: [i32; 3], radius: u16) -> ClientWorld {
        let registry = self.registry();
        let model = Arc::clone(registry.model().expect("the block values are fixed"));
        let edge = manifold_world::chunk::CHUNK_SIZE as i32;
        let r = i32::from(radius) + 1;
        let mut chunks = BTreeMap::new();
        for cx in (at[0] - r).div_euclid(edge) - 1..=(at[0] + r).div_euclid(edge) + 1 {
            for cy in (at[1] - r).div_euclid(edge) - 1..=(at[1] + r).div_euclid(edge) + 1 {
                for cz in (at[2] - r).div_euclid(edge) - 1..=(at[2] + r).div_euclid(edge) + 1 {
                    chunks.insert([cx, cy, cz], self.chunk_values([cx, cy, cz]));
                }
            }
        }
        let (snapshot, tables) = self
            .server
            .read_world(|w| {
                let registry = w.resource::<Arc<manifold_world::BlockRegistry>>();
                let snapshot = registry
                    .block_model()
                    .expect("the registry's model")
                    .snapshot();
                // Empty when the side froze none, as the host answers.
                let tables = if w.contains_resource::<Arc<manifold_block_model::BlockTables>>() {
                    w.resource::<Arc<manifold_block_model::BlockTables>>()
                        .tables_snapshot()
                } else {
                    Vec::new()
                };
                (snapshot, tables)
            })
            .unwrap();
        let built = manifold_block_model::BlockModel::from_snapshot(&snapshot)
            .expect("the registry snapshot decodes");
        let (tables, error) = enki_core::mask::ModTables::rebuild(built, &tables);
        assert!(error.is_none(), "the tables snapshot decodes: {error:?}");
        ClientWorld {
            chunks,
            model,
            tables,
            registry,
        }
    }
}

/// One call Enki made: the targets it covered, its fuel and grant (metered), and
/// its time.
#[derive(Clone, Copy, Debug)]
pub struct Call {
    pub targets: u64,
    pub fuel: Option<u64>,
    pub granted: Option<u64>,
    pub took: Duration,
}

/// Enki's client half's brush host: the world before the stroke and the client's
/// kernel of the brush mod, each call's cost kept.
pub struct ClientHost<'h> {
    pub world: &'h ClientWorld,
    pub hub: &'h manifold_wasm_host_core::extensions::ExtensionsHub,
    /// Each call's (fuel, grant) when metered, and its time.
    pub costs: Vec<(Option<(u64, u64)>, Duration)>,
}

impl BrushHost for ClientHost<'_> {
    fn chunk(&mut self, chunk: [i32; 3]) -> Option<Vec<u32>> {
        self.world.chunks.get(&chunk).cloned().flatten()
    }

    fn value_type(&mut self, value: u32) -> Option<u32> {
        enki::block_type(&self.world.model, value)
    }

    fn placed_value(
        &mut self,
        state: &str,
        turn: manifold_block_model::Orientation,
    ) -> Option<u32> {
        enki::placed_value(&self.world.model, state, turn)
    }

    fn invoke(&mut self, mod_id: &str, entry: &str, input: &[u8]) -> guest::KernelReply {
        let started = Instant::now();
        let reply =
            self.hub
                .invoke_metered("enki", mod_id, enki_brush_api::wire::POINT, entry, input);
        let took = started.elapsed();
        self.costs
            .push((reply.cost.map(|c| (c.used, c.granted)), took));
        if let Err(e) = &reply.output
            && !matches!(e, KernelError::BudgetExceeded)
        {
            diagnose(mod_id, entry, e, &reply, input);
        }
        guest_reply(reply)
    }

    fn call_grant(&mut self, mod_id: &str) -> Option<guest::KernelGrant> {
        self.hub
            .call_grant(enki_brush_api::wire::POINT, mod_id)
            .map(|g| guest::KernelGrant {
                base: g.hint.base,
                per_row: g.hint.per_row,
                rows: g.rows,
                fuel: g.fuel,
                metered: g.metered,
            })
    }
}

/// A failed call's request, said on stderr: what a failing test needs to see.
fn diagnose(mod_id: &str, entry: &str, e: &KernelError, reply: &KernelReply, input: &[u8]) {
    eprintln!(
        "enki_support: {mod_id}'s `{entry}` answered {e:?} ({} bytes in; cost {:?})",
        input.len(),
        reply.cost
    );
    if let Ok(req) =
        <enki_brush_api::wire::ApplyRequest as enki_brush_api::wire::Message>::decode(input)
    {
        eprintln!(
            "enki_support:   region {:?} {:?} ({} value bytes, {} missing words), {} targets, {} options, extensions {:?}",
            req.region.min,
            req.region.size,
            req.region.values.len(),
            req.region.missing.len(),
            req.targets.len(),
            req.options.iter().count(),
            req.extensions
                .iter()
                .map(|x| (x.tag, x.data.len()))
                .collect::<Vec<_>>()
        );
    }
}

/// The host's kernel reply as a mod reads it (`manifold_mod_substrate::extensions`,
/// what Enki's `BrushHost` answers): the same cases, field for field.
pub fn guest_reply(reply: KernelReply) -> guest::KernelReply {
    guest::KernelReply {
        output: reply.output.map_err(|e| match e {
            KernelError::UnknownProvider => guest::KernelError::UnknownProvider,
            KernelError::UnknownEntry => guest::KernelError::UnknownEntry,
            KernelError::UnknownPoint => guest::KernelError::UnknownPoint,
            KernelError::NotAKernel => guest::KernelError::NotAKernel,
            KernelError::Refused(why) => guest::KernelError::Refused(why),
            KernelError::Trapped => guest::KernelError::Trapped,
            KernelError::BudgetExceeded => guest::KernelError::BudgetExceeded,
            KernelError::OverGrant => guest::KernelError::OverGrant,
            KernelError::TooLarge => guest::KernelError::TooLarge,
            KernelError::Disabled(code) => guest::KernelError::Disabled(code),
        }),
        cost: reply.cost.map(|c| guest::KernelCost {
            granted: c.granted,
            used: c.used,
        }),
    }
}

/// Calls Enki's hover preview makes a client tick (`client/sdk/scripts.rs`'s
/// `PREVIEW_CALLS`).
pub const PREVIEW_CALLS: u32 = 2;

/// What Enki's preview of one dab did: the blocks it changes (by place, as state
/// strings), its calls, and the client ticks they took.
pub struct Preview {
    pub changes: BTreeMap<[i32; 3], String>,
    pub calls: Vec<Call>,
    pub ticks: u32,
}

/// Enki's preview of a stroke of one dab, as its client half makes one
/// (`client/sdk/scripts.rs`): the brush's options, named blocks, tables and
/// blueprints resolved as there, then [`PREVIEW_CALLS`] calls a client tick.
#[allow(clippy::too_many_arguments)]
pub fn preview(
    side: &ClientSide,
    world: &ClientWorld,
    brush: &str,
    at: [i32; 3],
    shape: enki_script::stroke::BrushShape,
    radius: u16,
    seed: u64,
    values: &OptionValues,
) -> Preview {
    let mut run = brush_run(side, world, brush, at, shape, radius, seed, values);
    let mut host = ClientHost {
        world,
        hub: side.hub(),
        costs: Vec::new(),
    };
    let mut calls = Vec::new();
    let mut ticks = 0;
    'ticks: for _ in 0..10_000 {
        ticks += 1;
        side.hub().begin_period();
        for _ in 0..PREVIEW_CALLS {
            let before = run.done();
            let made = host.costs.len();
            match run.call(&mut host, true) {
                Ok(Called::Ran) => {}
                Ok(Called::Throttled) => break,
                Ok(Called::Idle) => break 'ticks,
                Err(e) => panic!("{brush}'s preview fails: {e:?}"),
            }
            if let Some(&(cost, took)) = host.costs.get(made) {
                calls.push(Call {
                    targets: run.done() - before,
                    fuel: cost.map(|c| c.0),
                    granted: cost.map(|c| c.1),
                    took,
                });
            }
            if run.caught_up() {
                break 'ticks;
            }
        }
    }
    assert!(run.caught_up(), "{brush}'s preview finishes");
    let changes = run
        .changes()
        .into_iter()
        .filter(|(_, before, after)| *before != Some(*after))
        .map(|(pos, _, after)| {
            let name = world
                .registry
                .state_string(manifold_world::BlockId::from_raw(after as u16))
                .expect("a state the server has")
                .to_string();
            (pos, name)
        })
        .collect();
    Preview {
        changes,
        calls,
        ticks,
    }
}

/// Enki's run of a stroke of one dab, as its halves make one: the brush's options,
/// named blocks, tables and blueprints resolved over `world`, the dab's targets
/// listed.
#[allow(clippy::too_many_arguments)]
pub fn brush_run(
    side: &ClientSide,
    world: &ClientWorld,
    brush: &str,
    at: [i32; 3],
    shape: enki_script::stroke::BrushShape,
    radius: u16,
    seed: u64,
    values: &OptionValues,
) -> BrushRun {
    let row = side.row(brush);
    let catalogue = side.blueprints();
    let resolve = |name: &str| {
        world
            .registry
            .lookup_by_name(name)
            .map(|v| u32::from(v.raw()))
    };
    let options = enki::brushes::resolve_options(&row.descriptor, values, resolve, |key| {
        catalogue.number(key)
    })
    .expect("its options resolve");
    let named = enki::brushes::resolve_named(&row, resolve).expect("its blocks resolve");
    let blocks = StrokeBlocks {
        named,
        tables: enki::brushes::stroke_tables(&world.tables, row.traits.as_deref()),
        blueprints: enki::brushes::option_blueprints(&options, &catalogue),
    };
    let mut run = BrushRun::new(
        &row,
        options,
        blocks,
        seed,
        world.model.value_count() as u64,
        u64::from(enki_brush_api::wire::MAX_WRITES),
        1 << 20,
    );
    run.targets_mut().add_dab(at, shape, radius, |_| true);
    run
}

/// What a stroke's run did: every cell it wrote (by place: before and after) and
/// what its calls cost, and how many of them went to the lanes.
pub struct StrokeRun {
    pub changes: Vec<([i32; 3], Option<u32>, u32)>,
    pub cost: BrushCost,
    pub on_lanes: u64,
}

/// A stroke's run on the tick path, as Enki's server runs one on a host without
/// lanes: each call `invoke-metered`, a fresh period before each (no throttle).
pub fn tick_run(side: &ClientSide, world: &ClientWorld, mut run: BrushRun) -> StrokeRun {
    let mut host = ClientHost {
        world,
        hub: side.hub(),
        costs: Vec::new(),
    };
    loop {
        side.hub().begin_period();
        match run.call(&mut host, true) {
            Ok(Called::Ran) => {}
            Ok(Called::Throttled) => panic!("a fresh period throttles no call"),
            Ok(Called::Idle) => break,
            Err(e) => panic!("the stroke fails in the tick: {e:?}"),
        }
    }
    assert!(run.caught_up(), "the stroke finishes in the tick");
    StrokeRun {
        changes: run.changes(),
        cost: run.cost(),
        on_lanes: 0,
    }
}

/// Job lanes of the test's own over the client's copy of the brush mod: Enki the
/// provider, the brush mod's component on each lane, metered, as a host's lanes run
/// a stroke's batches (`jobs.submit-kernel`, engine E3; Enki K6). A host spawns
/// `min(cores - 2, 4)` lanes; these spawn as many as asked.
pub struct BrushLanes {
    pub hub: JobsHub,
    /// The lanes' kernel loader: how their instances start each call.
    pub kernels: manifold_wasm_host::kernel::WasmtimeKernelLoader,
}

impl ClientSide {
    /// The client orchestrator's index of mod `id`: the key its hubs and lanes use.
    fn index_of(&self, id: &str) -> u32 {
        self.orch
            .mods
            .iter()
            .position(|m| m.id == id)
            .unwrap_or_else(|| panic!("the client loads {id}")) as u32
    }

    /// `lanes` job lanes running the brush mod's kernel calls.
    pub fn lanes(&self, lanes: u32) -> BrushLanes {
        let enki = self.index_of("enki");
        let brushes = self.index_of(MOD);
        let kernel = self.orch.mods[brushes as usize]
            .instance
            .lock()
            .unwrap()
            .kernel_module()
            .clone();
        let shared = Arc::new(JobLanesShared::new());
        let executor = manifold_wasm_host::jobs::WasmtimeJobLanes::spawn(
            &shared,
            BTreeMap::from([(
                brushes,
                manifold_wasm_host::jobs::JobLaneModule::extender(kernel),
            )]),
            lanes,
        )
        .expect("the lanes start");
        assert_eq!(executor.lane_count(), lanes);
        let kernels = executor.kernels().clone();
        let provider = JobModule {
            index: enki,
            id: "enki".into(),
            section: manifold_modloader::jobs::JobsSection {
                kinds: Vec::new(),
                max_queued: 1 << 16,
                ..manifold_modloader::jobs::JobsSection::default()
            },
            trust: manifold_hook_abi::kernel::Trust::Trusted,
        };
        BrushLanes {
            hub: JobsHub::new(
                manifold_wasm_host_core::capability::platform::CallSide::Client,
                vec![provider],
                shared,
                Some(Box::new(executor)),
            ),
            kernels,
        }
    }
}

impl BrushLanes {
    /// Submit a call of brush `brush_id` (`<mod>:<local>`) to the lanes, in job
    /// group `group`, checked against `points` as `invoke` checks it.
    pub fn submit(&self, points: &ExtensionsHub, brush_id: &str, input: Vec<u8>, group: u64) {
        self.hub
            .submit_kernel(
                "enki",
                KernelJobSpec {
                    mod_id: MOD.into(),
                    point: enki_brush_api::wire::POINT.into(),
                    entry: brush_id.into(),
                    input,
                    group,
                    priority: JobPriority::Interactive,
                },
                Some(points),
            )
            .expect("the lanes take the call");
    }

    /// Wait for every call out to finish, and take their replies, a group's in
    /// submission order.
    pub fn settle(&self, points: &ExtensionsHub) -> Vec<KernelReply> {
        assert!(
            self.hub.shared().wait_settled(Duration::from_secs(120)),
            "the lanes settle"
        );
        self.hub.collect(Some(points));
        self.hub
            .take_completed_ext("enki")
            .into_iter()
            .map(|done| match done.outcome {
                JobOutcomeExt::Kernel(reply) => reply,
                other => panic!("a brush call on the lanes ended {other:?}"),
            })
            .collect()
    }
}

/// A stroke's run on the lanes, as Enki's server sends one (K6): each batch out once
/// final, at most `enki::server::brush::LANE_BATCHES` out at once, all in one job
/// group, their answers folded in submission order.
pub fn lane_run(
    side: &ClientSide,
    world: &ClientWorld,
    lanes: &BrushLanes,
    brush: &str,
    mut run: BrushRun,
) -> StrokeRun {
    let mut host = ClientHost {
        world,
        hub: side.hub(),
        costs: Vec::new(),
    };
    let id = brush_ref(brush).id;
    let mut sent = 0;
    loop {
        while run.in_flight() < enki::server::brush::LANE_BATCHES {
            match run.lane_call(&mut host, true) {
                Ok(Some(input)) => {
                    lanes.submit(side.hub(), &id, input, 1);
                    sent += 1;
                }
                Ok(None) => break,
                Err(e) => panic!("{brush}'s batch for the lanes fails: {e:?}"),
            }
        }
        if run.in_flight() == 0 {
            break;
        }
        for reply in lanes.settle(side.hub()) {
            match run.fold_lane(&mut host, guest_reply(reply)) {
                Ok(LaneFold::Folded) => {}
                other => panic!("{brush}'s batch on the lanes: {other:?}"),
            }
        }
    }
    assert!(run.caught_up(), "the stroke finishes on the lanes");
    assert!(host.costs.is_empty(), "no call ran in the tick");
    StrokeRun {
        changes: run.changes(),
        cost: run.cost(),
        on_lanes: sent,
    }
}
