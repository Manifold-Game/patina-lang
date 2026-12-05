//! The rig of the `proofs_r8_harness_*` tests (decision-proofs, unit r8/harness): the
//! test mod `tests/mods/patina-r8-harness` built in a temporary folder, a development
//! session serving it with a players' pack, one player, and the helpers the tests
//! read and drive it with. The cases are set up with the engine's test hooks
//! (`manifold_mod_test::Server`: `save_now`, `fill_water_intake`, `hold_cells`,
//! `apply_now_as`, `item_ops_now`, `worlds_of_kind`, `view_in`).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use manifold_world::chunk::BlockPos;
use manifold_world::{BlockRegistry, WorldSpaceId};

use crate::support::{self, Session, copy_sources, player_pack};

pub const MOD: &str = "patina-r8-harness";
pub const PACK: &str = "patina-e2e-r8-harness";

pub struct Rig {
    pub server: Server,
    pub player: Client,
    /// The player's connection id.
    pub peer: u64,
    /// The player's body.
    pub body: u64,
    pub at: glam::Vec3,
    pub session: Session,
    pub tmp: tempfile::TempDir,
    with: Vec<PathBuf>,
}

fn serve(tmp: &Path, with: &[PathBuf], name: &str) -> (Server, Client, u64, u64, glam::Vec3) {
    let mut test = ModTest::at(tmp.join(MOD)).with_dev_mod(tmp.join(PACK));
    for dir in with {
        test = test.with_dev_mod(dir);
    }
    let booted = test.boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let (player, peer, body) = join(&mut server, name);
    server.step(10).unwrap();
    let at = support::position(&mut server, body);
    (server, player, peer, body, at)
}

/// `name` joins `server`: the client, its connection id and its body, once it has one.
pub fn join(server: &mut Server, name: &str) -> (Client, u64, u64) {
    let mut player = server.join(name).expect("the player joins");
    let peer = player.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        body = support::body_of(server, peer);
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut player], 1).unwrap();
    }
    (player, peer, body.expect("a body"))
}

/// Build the Patina test mod `name` into `tmp`: its folder.
pub fn build_other(tmp: &Path, name: &str) -> PathBuf {
    let dir = tmp.join(name);
    copy_sources(name, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("{name} compiles: {e:#?}"));
    dir
}

/// The rig, with `with` more Patina test mods built and served beside it.
pub fn rig_with(with: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let with: Vec<PathBuf> = with.iter().map(|n| build_other(tmp.path(), n)).collect();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let (server, player, peer, body, at) = serve(tmp.path(), &with, "ada");
    Rig {
        server,
        player,
        peer,
        body,
        at,
        session,
        tmp,
        with,
    }
}

pub fn rig() -> Rig {
    rig_with(&[])
}

impl Rig {
    /// Shut the server down and serve the saved world again, the player joined
    /// again. No tick runs between the last step and the shutdown.
    pub fn restart(self) -> Rig {
        let Rig {
            server,
            player,
            session,
            tmp,
            with,
            ..
        } = self;
        drop(player);
        server.shutdown().unwrap();
        let (server, player, peer, body, at) = serve(tmp.path(), &with, "ada");
        Rig {
            server,
            player,
            peer,
            body,
            at,
            session,
            tmp,
            with,
        }
    }

    pub fn rate(&mut self) -> u32 {
        support::tick_rate(&mut self.server)
    }

    /// Step `secs` seconds of ticks, the player's messages handled.
    pub fn play(&mut self, secs: f32) {
        let ticks = (secs * self.rate() as f32).round() as u32;
        self.ticks(ticks);
    }

    /// Step `n` ticks.
    pub fn ticks(&mut self, n: u32) {
        self.server.step_with(&mut [&mut self.player], n).unwrap();
    }

    /// The cell `dx` blocks along x and `dz` along z from the player's feet.
    pub fn cell_at(&self, dx: i32, dz: i32) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + dx,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32 + dz,
        ]
    }

    /// The mod's block `name` at `pos`, as the engine's own set does, and two ticks.
    pub fn put(&mut self, pos: [i32; 3], name: &str) {
        let key = format!("{MOD}:{name}");
        self.server.set_block(pos, &key).unwrap();
        self.ticks(2);
        assert_eq!(self.server.block_at(pos).unwrap(), Some(key));
    }

    /// The block at `pos` of the default world, by name.
    pub fn block(&mut self, pos: [i32; 3]) -> Option<String> {
        self.server.block_at(pos).unwrap()
    }

    /// Property `name` of the cell at `pos` of the default world.
    pub fn prop(&mut self, pos: [i32; 3], name: &'static str) -> Option<String> {
        self.server
            .with_world(move |world| {
                let registry = {
                    let resources = world.resources_ref();
                    Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
                };
                let value = manifold_server_state::script_edit::block_at(
                    world,
                    WorldSpaceId::DEFAULT,
                    BlockPos::new(pos[0], pos[1], pos[2]),
                )?;
                registry.prop_text(value, name)
            })
            .unwrap()
    }

    /// The count of the counting block at `pos`.
    pub fn count(&mut self, pos: [i32; 3]) -> i64 {
        self.prop(pos, "count")
            .expect("a counting block")
            .parse()
            .unwrap()
    }

    /// The bytes of block component `key` (a full key) on the cell at `pos` of the
    /// default world.
    pub fn component_at(&mut self, pos: [i32; 3], key: &str) -> Option<Vec<u8>> {
        let key = key.to_string();
        self.server
            .with_world(move |world| {
                manifold_server_state::script_edit::component_at(
                    world,
                    WorldSpaceId::DEFAULT,
                    BlockPos::new(pos[0], pos[1], pos[2]),
                    &key,
                )
                .expect("a loaded cell")
            })
            .unwrap()
    }

    /// The record of `key` (a full key) the engine holds for the block that broke at
    /// `pos` of the default world, for the walk of its `on broken`.
    pub fn broken_record(&mut self, pos: [i32; 3], key: &str) -> Option<Vec<u8>> {
        let key = key.to_string();
        self.server
            .with_world(move |world| {
                manifold_server_state::block_events::broken_component_at(
                    world,
                    WorldSpaceId::DEFAULT,
                    BlockPos::new(pos[0], pos[1], pos[2]),
                    &key,
                )
                .expect("a known component")
            })
            .unwrap()
    }

    /// The player uses the block at `pos` of world space `space`, as the engine
    /// queues a use. Whether a handler hears it.
    pub fn use_in(&mut self, space: WorldSpaceId, pos: [i32; 3]) -> bool {
        let (peer, body) = (self.peer, self.body);
        let body = (body, support::durable(&mut self.server, body));
        self.server
            .with_world(move |world| {
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let value = manifold_server_state::script_edit::block_at(world, space, at)
                    .expect("a block there");
                manifold_server_state::block_events::queue_use(world, space, at, value, body, peer)
            })
            .unwrap()
    }

    /// The player uses the block at `pos` of the default world.
    pub fn use_block(&mut self, pos: [i32; 3]) {
        assert!(
            self.use_in(WorldSpaceId::DEFAULT, pos),
            "a handler hears the use"
        );
    }

    /// The carrier of world space `space`, which carries the mod's world components.
    pub fn world_carrier(&mut self, space: WorldSpaceId) -> u64 {
        self.server
            .with_world(move |world| {
                world
                    .hecs_ref()
                    .query::<(
                        &manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>,
                        &manifold_engine::InWorldSpace,
                    )>()
                    .iter()
                    .find(|(_, (c, s))| {
                        c.get().0 == manifold_engine::scope_carrier::Scope::World && s.0 == space
                    })
                    .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
            })
            .unwrap()
            .expect("the world has a carrier")
    }

    /// World space `space`'s log (`scripts/harness.pta`): busy, other, kept, broken,
    /// later, first, neither, gave.
    pub fn log_in(&mut self, space: WorldSpaceId) -> Vec<i64> {
        let carrier = self.world_carrier(space);
        let b = support::part_or_none(&mut self.server, carrier, &format!("{MOD}:log"))
            .unwrap_or_default();
        if b.is_empty() {
            return vec![0; 8];
        }
        support::ints(&b)
    }

    /// The default world's log.
    pub fn world_log(&mut self) -> Vec<i64> {
        self.log_in(WorldSpaceId::DEFAULT)
    }

    /// The server's script problems as the feed words them.
    pub fn notices(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }

    pub fn no_problems(&mut self) {
        let n = self.notices();
        assert!(n.is_empty(), "no script problems: {n:#?}");
    }

    /// Every entry of the item ledger not yet written to the store, as text.
    pub fn ledger(&mut self) -> Vec<String> {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_server_state::items::ItemLedger>()
                    .entries()
                    .map(|e| format!("{:?}", e.body))
                    .collect()
            })
            .unwrap()
    }

    /// The player's lasting id (its uuid) on the server.
    pub fn uuid(&mut self) -> [u8; 16] {
        let peer = self.peer;
        self.server
            .with_world(move |world| {
                world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.player_id == peer)
                    .map(|e| e.persistent_uuid.0)
            })
            .unwrap()
            .expect("connected")
    }

    /// Spawn archetype `key` (a full key) `dx` metres beside the player.
    pub fn spawn(&mut self, key: &str, dx: f32) -> u64 {
        let at = self.at + glam::Vec3::new(dx, 0.0, 2.0);
        support::spawn(&mut self.server, key, at)
    }

    /// The player asks request `name` of component `component` (a full key) on
    /// `target`, with `args` (client code's bytes), as the engine takes a client's
    /// request. Not stepped.
    pub fn request(&mut self, target: u64, component: &str, name: &str, args: Vec<u8>) {
        let (peer, uuid) = (self.peer, self.uuid());
        let key = component.to_string();
        let name = name.to_string();
        self.server
            .with_world(move |world| {
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    manifold_ecs::Entity::from_bits(target).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world, peer, uuid, subject, &key, &name, args, false,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap()
            .expect("the request is taken");
    }

    /// Every script problem of the server with how many times it was made.
    pub fn failures(&mut self) -> Vec<(String, u32)> {
        self.server
            .with_world(|world| {
                use manifold_wasm_host_core::diagnostics::FeedRecord;
                let mut out: Vec<(u64, String, u32)> = Vec::new();
                for (_, record) in world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                    .since(0)
                {
                    match record {
                        FeedRecord::Problem(p) => out.push((p.id, p.notice(), 1)),
                        FeedRecord::Repeated { problem, count, .. } => {
                            if let Some(o) = out.iter_mut().find(|o| o.0 == problem) {
                                o.2 = count;
                            }
                        }
                        _ => {}
                    }
                }
                out.into_iter().map(|(_, n, c)| (n, c)).collect()
            })
            .unwrap()
    }
}

/// Client code's postcard of an `int`: a zigzag varint.
pub fn int(v: i64) -> Vec<u8> {
    let mut u = ((v << 1) ^ (v >> 63)) as u64;
    let mut out = Vec::new();
    loop {
        let b = (u & 0x7f) as u8;
        u >>= 7;
        if u == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}
