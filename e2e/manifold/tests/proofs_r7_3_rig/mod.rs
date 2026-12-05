//! The rig of the `proofs_r7_3_*` tests (decision-proofs, unit r7/proofs-3): the test
//! mod `tests/mods/patina-r7-proofs-3` built in a temporary folder, a development
//! session serving it with a players' pack, one player, and the helpers the tests
//! read and drive it with.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};

use crate::support::{self, Session, copy_sources, player_pack};

pub const MOD: &str = "patina-r7-proofs-3";
pub const PACK: &str = "patina-e2e-r7-proofs-3";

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
    /// The players' pack's extra files, kept for a restart.
    extra: Vec<(String, String)>,
    with: Vec<PathBuf>,
    /// The world's seed.
    seed: u64,
}

/// Serve the mod and the pack (and `with`, more dev mods) from `tmp`, with `name`
/// joined.
fn serve(
    tmp: &Path,
    with: &[PathBuf],
    name: &str,
    seed: u64,
) -> (Server, Client, u64, u64, glam::Vec3) {
    let mut test = ModTest::at(tmp.join(MOD)).with_dev_mod(tmp.join(PACK));
    for dir in with {
        test = test.with_dev_mod(dir);
    }
    let booted = test.boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions {
                seed,
                ..ServeOptions::default()
            }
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
    let body = body.expect("a body");
    (player, peer, body)
}

/// The rig: the mod built, `parts` on every player's body, `extra` more files of the
/// players' pack (a path and its text), and `with` more dev mods the mod's scripts
/// may name and the session loads.
pub fn rig_with(parts: &[&str], extra: &[(&str, &str)], with: &[PathBuf]) -> Rig {
    rig_seeded(parts, extra, with, ServeOptions::default().seed)
}

/// [`rig_with`], the world seeded with `seed`.
pub fn rig_seeded(parts: &[&str], extra: &[(&str, &str)], with: &[PathBuf], seed: u64) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, with);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, parts, true);
    for (rel, text) in extra {
        support::write(&pack, rel, text);
    }
    let (server, player, peer, body, at) = serve(tmp.path(), with, "ada", seed);
    Rig {
        server,
        player,
        peer,
        body,
        at,
        session,
        tmp,
        extra: extra
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect(),
        with: with.to_vec(),
        seed,
    }
}

pub fn rig() -> Rig {
    rig_with(&[], &[], &[])
}

impl Rig {
    /// Shut the server down, wait `off` of real time, and serve the saved world again,
    /// the player joined again.
    pub fn restart_after(self, off: std::time::Duration) -> Rig {
        self.restart_with(|_| std::thread::sleep(off))
    }

    /// Shut the server down, run `between` on the session's folder (its saves are
    /// `saves`), and serve the saved world again, the player joined again.
    pub fn restart_with(self, between: impl FnOnce(&Path)) -> Rig {
        let Rig {
            server,
            player,
            session,
            tmp,
            extra,
            with,
            seed,
            ..
        } = self;
        drop(player);
        server.shutdown().unwrap();
        between(tmp.path());
        let (server, player, peer, body, at) = serve(tmp.path(), &with, "ada", seed);
        Rig {
            server,
            player,
            peer,
            body,
            at,
            session,
            tmp,
            extra,
            with,
            seed,
        }
    }

    pub fn rate(&mut self) -> u32 {
        support::tick_rate(&mut self.server)
    }

    /// Step `secs` seconds of ticks, the player's messages handled.
    pub fn play(&mut self, secs: f32) {
        let ticks = (secs * self.rate() as f32).round() as u32;
        self.server
            .step_with(&mut [&mut self.player], ticks)
            .unwrap();
    }

    /// Step `n` ticks.
    pub fn ticks(&mut self, n: u32) {
        self.server.step_with(&mut [&mut self.player], n).unwrap();
    }

    /// Spawn the mod's archetype `name` (or a full key) `dx` metres beside the player.
    pub fn spawn(&mut self, name: &str, dx: f32) -> u64 {
        let at = self.at + glam::Vec3::new(dx, 0.0, 2.0);
        let key = if name.contains(':') {
            name.to_string()
        } else {
            format!("{MOD}:{name}")
        };
        support::spawn(&mut self.server, &key, at)
    }

    /// The ints of the mod's part `part` (`stamp--public`) on `entity`.
    pub fn ints(&mut self, entity: u64, part: &str) -> Vec<i64> {
        let b = self.bytes(entity, part);
        support::ints(&b)
    }

    /// The bytes of the mod's part `part` on `entity`; empty when it has none.
    pub fn bytes(&mut self, entity: u64, part: &str) -> Vec<u8> {
        support::part_or_none(&mut self.server, entity, &format!("{MOD}:{part}"))
            .unwrap_or_default()
    }

    /// The entity whose lasting id is `id`, if it is in the world.
    pub fn by_id(&mut self, id: u64) -> Option<u64> {
        self.server
            .with_world(move |world| {
                manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
            })
            .unwrap()
    }

    pub fn durable(&mut self, entity: u64) -> u64 {
        support::durable(&mut self.server, entity)
    }

    pub fn alive(&mut self, entity: u64) -> bool {
        support::alive(&mut self.server, entity)
    }

    /// Despawn `entity`, as the engine's own despawn does.
    pub fn despawn(&mut self, entity: u64) {
        self.server
            .with_world(move |world| {
                let e = Entity::from_bits(entity).unwrap();
                world
                    .despawn_with(
                        e,
                        manifold_ecs::DespawnReason::Destroyed,
                        manifold_ecs::Cause::Console,
                    )
                    .expect("the entity is there");
            })
            .unwrap();
    }

    /// The server's script problems as the feed words them.
    pub fn notices(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }

    pub fn no_problems(&mut self) {
        let n = self.notices();
        assert!(n.is_empty(), "no script problems: {n:#?}");
    }

    /// The mod's script log lines: their level and words.
    pub fn log(&mut self) -> Vec<(String, String)> {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                    .logs()
                    .filter(|l| l.module.as_str() == MOD)
                    .map(|l| (format!("{:?}", l.level), l.message.clone()))
                    .collect()
            })
            .unwrap()
    }

    /// Save `f` of the script `file`'s text as it, and have the server reload it.
    pub fn edit(&mut self, file: &str, f: impl FnOnce(String) -> String) {
        let text = self.session.file(file);
        let new = f(text.clone());
        assert_ne!(new, text, "the edit changes {file}");
        let saved = self
            .session
            .save(file, &new)
            .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
        assert!(saved.wrote, "the edit wrote a new component");
        support::reload::reloaded_with(&mut self.server, &mut [&mut self.player], MOD);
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

/// A player's connection id and lasting id.
pub type Sender = (u64, [u8; 16]);

impl Rig {
    /// The player's sender.
    pub fn ada(&mut self) -> Sender {
        (self.peer, self.uuid())
    }

    /// The sender of the client connected as `peer`.
    pub fn sender(&mut self, peer: u64) -> Sender {
        let uuid = self
            .server
            .with_world(move |world| {
                world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.player_id == peer)
                    .map(|e| e.persistent_uuid.0)
            })
            .unwrap()
            .expect("connected");
        (peer, uuid)
    }

    /// `from` asks request `name` of the mod's component `component` on `target` (its
    /// entity), with `args` (client code's bytes, or a screen's when `screen`), as the
    /// engine takes a client's request. Not stepped. The engine's refusal, in words.
    pub fn request(
        &mut self,
        from: Sender,
        target: u64,
        component: &str,
        name: &str,
        args: Vec<u8>,
        screen: bool,
    ) -> Result<(), String> {
        let key = format!("{MOD}:{component}");
        let name = name.to_string();
        self.server
            .with_world(move |world| {
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    Entity::from_bits(target).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world, from.0, from.1, subject, &key, &name, args, screen,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap()
    }

    /// The default world's carrier, which carries the mod's world components.
    pub fn world_carrier(&mut self) -> u64 {
        self.server
            .with_world(|world| {
                world
                    .hecs_ref()
                    .query::<(
                        &manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>,
                        &manifold_engine::InWorldSpace,
                    )>()
                    .iter()
                    .find(|(_, (c, space))| {
                        c.get().0 == manifold_engine::scope_carrier::Scope::World
                            && space.0 == manifold_world::WorldSpaceId::DEFAULT
                    })
                    .map(|(e, _)| Entity(e).to_bits())
            })
            .unwrap()
            .expect("the default world has a carrier")
    }

    /// Whether `player` has the mod's screen `name` open.
    pub fn screen_open(&mut self, player: [u8; 16], name: &str) -> bool {
        let key = format!("{MOD}:{name}");
        self.server
            .read_world(move |world| manifold_server_state::screens::is_open(world, player, &key))
            .unwrap()
    }

    /// Close `player`'s screen `name`, as the server does. Whether one was open.
    pub fn close_screen(&mut self, player: [u8; 16], name: &str) -> bool {
        let key = format!("{MOD}:{name}");
        self.server
            .with_world(move |world| manifold_server_state::screens::close(world, player, &key))
            .unwrap()
    }

    /// The world's teams of the mod's kind `kind`: each one's entity and its members'
    /// lasting ids.
    pub fn teams(&mut self, kind: &str) -> Vec<(u64, Vec<[u8; 16]>)> {
        let kind = format!("{MOD}:{kind}");
        self.server
            .with_world(move |world| {
                world
                    .hecs_ref()
                    .query::<&manifold_engine::teams::Team>()
                    .iter()
                    .filter(|(_, team)| team.kinds.iter().any(|k| *k == kind))
                    .map(|(e, team)| {
                        (
                            Entity(e).to_bits(),
                            team.members.iter().map(|m| m.player).collect(),
                        )
                    })
                    .collect()
            })
            .unwrap()
    }
}

impl Rig {
    /// The mod's script log lines: their words, and whether the run that wrote each
    /// was undone.
    pub fn log_undone(&mut self) -> Vec<(String, bool)> {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                    .logs()
                    .filter(|l| l.module.as_str() == MOD)
                    .map(|l| (l.message.clone(), l.undone))
                    .collect()
            })
            .unwrap()
    }
}

impl Rig {
    /// Every script problem of the server with how many times it was made: the
    /// feed folds a repeat of a recent problem (its mod, entry, kind and place) into
    /// the first one's count.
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

impl Rig {
    /// Every entity carrying the engine part `key` (a full key), with its bytes, in
    /// the order of their handles.
    pub fn carrying(&mut self, key: &str) -> Vec<(u64, Vec<u8>)> {
        let id = patina_manifold::decls::type_id(key);
        self.server
            .with_world(move |world| {
                let mut found: Vec<(u64, Vec<u8>)> = world
                    .hecs_ref()
                    .query::<&manifold_engine::DynComponents>()
                    .iter()
                    .filter_map(|(e, bag)| {
                        bag.get_bytes(id).map(|b| (Entity(e).to_bits(), b.to_vec()))
                    })
                    .collect();
                found.sort();
                found
            })
            .unwrap()
    }

    /// The mod's protections as the engine keeps them: each one's reason, words as
    /// stored, and the cells its boxes cover.
    pub fn protections(&mut self) -> Vec<(String, Vec<[i32; 3]>)> {
        self.server
            .with_world(|world| {
                let all = world.resource::<manifold_server_state::protections::Protections>();
                all.of(MOD)
                    .iter()
                    .map(|p| {
                        let mut cells = Vec::new();
                        for b in &p.boxes {
                            for x in b.min.x..=b.max.x {
                                for y in b.min.y..=b.max.y {
                                    for z in b.min.z..=b.max.z {
                                        cells.push([x, y, z]);
                                    }
                                }
                            }
                        }
                        cells.sort();
                        (format!("{:?}", p.reason), cells)
                    })
                    .collect()
            })
            .unwrap()
    }
}

// ---- Blocks -------------------------------------------------------------------------

use manifold_world::chunk::BlockPos;
use manifold_world::{BlockRegistry, WorldSpaceId};
use std::sync::Arc;

impl Rig {
    /// The cell `dx` blocks along x and `dz` along z from the player's feet.
    pub fn cell_at(&self, dx: i32, dz: i32) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + dx,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32 + dz,
        ]
    }

    /// The first cell, at the player's feet's height, of the chunk they stand in.
    pub fn chunk_corner(&self) -> [i32; 3] {
        let c = |v: f32| (v.floor() as i32).div_euclid(16) * 16;
        [c(self.at.x), self.at.y.floor() as i32, c(self.at.z)]
    }

    /// The mod's block `name` at `pos`, as the engine's own set does, and two ticks.
    pub fn put(&mut self, pos: [i32; 3], name: &str) {
        let key = format!("{MOD}:{name}");
        self.server.set_block(pos, &key).unwrap();
        self.ticks(2);
        assert_eq!(self.server.block_at(pos).unwrap(), Some(key));
    }

    /// Property `name` of the cell at `pos`, as the engine says it.
    pub fn prop(&mut self, pos: [i32; 3], name: &'static str) -> Option<String> {
        self.props(vec![pos], name).pop().flatten()
    }

    /// Property `name` of each cell of `cells`, read in one go.
    pub fn props(&mut self, cells: Vec<[i32; 3]>, name: &'static str) -> Vec<Option<String>> {
        self.server
            .with_world(move |world| {
                let registry = {
                    let resources = world.resources_ref();
                    Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
                };
                cells
                    .iter()
                    .map(|pos| {
                        let value = manifold_server_state::script_edit::block_at(
                            world,
                            WorldSpaceId::DEFAULT,
                            BlockPos::new(pos[0], pos[1], pos[2]),
                        )?;
                        registry.prop_text(value, name)
                    })
                    .collect()
            })
            .unwrap()
    }

    /// The counts of `cells` (their `count` property), read in one go.
    pub fn counts(&mut self, cells: &[[i32; 3]]) -> Vec<i64> {
        self.props(cells.to_vec(), "count")
            .into_iter()
            .map(|c| c.expect("a counting block").parse().unwrap())
            .collect()
    }

    /// The bytes of block component `key` (a full key) on the cell at `pos`.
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

    /// The player uses the block at `pos`, as the engine queues a use.
    pub fn use_block(&mut self, pos: [i32; 3]) {
        let (peer, body) = (self.peer, self.body);
        let body = (body, self.durable(body));
        let heard = self
            .server
            .with_world(move |world| {
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let value =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                manifold_server_state::block_events::queue_use(
                    world,
                    WorldSpaceId::DEFAULT,
                    at,
                    value,
                    body,
                    peer,
                )
            })
            .unwrap();
        assert!(heard, "a handler hears the use");
    }

    /// The player breaks the cell at `pos` (`submit_cell_break` as them, as a hit's
    /// break is), its yield dropping.
    pub fn break_as_player(&mut self, pos: [i32; 3]) {
        let peer = self.peer;
        let submitted = self
            .server
            .with_world(move |world| {
                use manifold_server_state::items::use_::{CellBreaker, submit_cell_break};
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let now =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                let uuid = world
                    .resource::<manifold_server_state::items::ItemConnections>()
                    .conns
                    .get(&peer)
                    .expect("the player's item session")
                    .uuid;
                let by = CellBreaker::Player { peer, uuid };
                submit_cell_break(world, by, WorldSpaceId::DEFAULT, at, now, true)
            })
            .unwrap();
        assert!(submitted, "the break was submitted");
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

    /// The custody records the item store keeps: each one's purpose and record, as text.
    pub fn custody(&mut self) -> Vec<String> {
        self.server
            .with_world(|world| {
                let store = world.resource::<manifold_server_state::items::ItemCustodyStore>();
                let store = store.0.lock().unwrap();
                store
                    .records()
                    .map(|rec| format!("{:?} {:?}", rec.spec.purpose, rec))
                    .collect::<Vec<_>>()
            })
            .unwrap()
    }

    /// How many items of `kind` (a full key) the player's bag holds.
    pub fn held(&mut self, kind: &str) -> u64 {
        let body = self.body;
        let kind = kind.to_string();
        self.server
            .with_world(move |world| {
                manifold_server_state::items::query::count_on(
                    world,
                    Entity::from_bits(body).unwrap(),
                    &kind,
                    &manifold_item::ops::SectionSel::All,
                )
            })
            .unwrap()
            .unwrap_or(0)
    }

    /// The default world's log (`scripts/log.pta`): busy, deferred, vanished, calls,
    /// missed, far, kept, broken, fired.
    pub fn world_log(&mut self) -> Vec<i64> {
        let carrier = self.world_carrier();
        let b = self.bytes(carrier, "log");
        if b.is_empty() {
            return vec![0; 10];
        }
        support::ints(&b)
    }

    /// The block ticks' scheduler's counts.
    pub fn tick_stats(&mut self) -> manifold_server_state::block_ticks::BlockTickStats {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_server_state::block_ticks::BlockTicks>()
                    .stats()
            })
            .unwrap()
    }
}
