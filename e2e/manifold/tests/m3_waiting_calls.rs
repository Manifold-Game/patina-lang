//! `docs/patina-1.0.md` 166 and 167, in a headless Manifold server.
//!
//! - **166 (M3):** a call on another entity's function that waits makes the caller wait,
//!   as one task. The world's `Lever` calls `player.Bell.toll(1)` when a player joins:
//!   `Bell` is on every player's body, and `toll` waits a second twice before it answers.
//!   The caller wakes with the answer; removing `Bell` from the body while it tolls
//!   cancels the caller with it, whose `defer` runs, and nothing is answered.
//! - **167:** a call that gives nothing, on an entity spawned in this run, is held until
//!   the entity exists wherever the call is written. The world's `Spawner` spawns a
//!   `Target` a second after a player joins and hands it to `arm`, another function,
//!   which calls `e.Target.mark(7)`: made the next tick. A call there that needs an answer still
//!   fails the run, which then spawns nothing.
//!
//! The mod is written here: `Bell` on every player's body, `Lever` and `Spawner` the
//! world's, `Target` on a prefab. Each test loads the components it is about.

mod support;

use std::path::Path;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-m3";
const PACK: &str = "patina-m3-pack";
const BELL: &str = "patina-m3:bell";
const BELL_PUBLIC: &str = "patina-m3:bell--public";
const LEVER: &str = "patina-m3:lever";
const LEVER_PUBLIC: &str = "patina-m3:lever--public";
const SPAWNER: &str = "patina-m3:spawner";
const SPAWNER_PUBLIC: &str = "patina-m3:spawner--public";
const TARGET_PUBLIC: &str = "patina-m3:target--public";

const MOD_TOML: &str = r#"[package]
id = "patina-m3"
name = "patina-m3"
display_name = "Patina M3"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_m3.component.wasm"
data_format = 1

[permissions]
uses = ["entity.spawn"]

[runtime]
memory = "scratch"
"#;

/// The world's components: `components`, by key.
fn world(components: &[&str]) -> String {
    let keys: Vec<String> = components.iter().map(|c| format!("{c:?}")).collect();
    format!(
        "ScopeComponents(\n    id: \"patina-m3:world\",\n    scope: World,\n    components: [{}],\n)\n",
        keys.join(", ")
    )
}

/// The prefab `Spawner` makes.
const TARGET_RON: &str = r#"Archetype(id: "patina-m3:target", persistence: Saved,
    components: {
        "manifold-sim:position": (),
        "patina-m3:target": (),
        "patina-m3:target--public": (),
    })
"#;

/// `Target`, on the prefab: `mark` gives nothing, `count` answers.
const TARGET_PTA: &str = "component Target {
    var hits = 0
    sync var marks = 0

    pub fn mark(n: int) {
        marks += n
        hits += 1
    }

    pub fn count() -> int {
        return marks
    }
}
";

/// The world's `Spawner`: a second after a player joins it spawns a `Target` by
/// them and hands it to `arm`, which calls `mark` on it: a call that gives nothing,
/// written outside the function that spawned the entity.
const SPAWNER_PTA: &str = "component Spawner {
    let target: Prefab with Target = @patina-m3:target
    sync var spawned = 0
    sync var asked = 0

    on player_joined(player: Player) {
        // A second on, their body stands in the world and the ground by it is loaded.
        wait 1s
        spawned += 1
        let made = world.spawn(target, at: player.position)
        arm(made)
    }

    fn arm(e: Entity with Target) {
        e.Target.mark(7)
    }
}
";

/// [`SPAWNER_PTA`] whose `arm` also asks the new entity for an answer.
fn spawner_that_asks() -> String {
    SPAWNER_PTA.replace(
        "        e.Target.mark(7)\n",
        "        e.Target.mark(7)\n        asked = e.Target.count()\n",
    )
}

/// `Bell` on a player's body: `toll` waits a second, tolls, waits again, tolls, and
/// answers how many times it has tolled.
const BELL_PTA: &str = "component Bell {
    var rung = 0
    sync var tolls = 0

    pub fn toll(times: int) -> int {
        wait 1s
        tolls += times
        wait 1s
        tolls += times
        rung += 1
        return tolls
    }
}
";

/// The world's `Lever`: when a player joins it calls their `Bell.toll`, which waits,
/// and keeps the answer; its `defer` runs however the handler ends.
const LEVER_PTA: &str = "component Lever {
    var pulls = 0
    sync var asked = 0
    sync var heard = 0
    sync var cleaned = 0

    on player_joined(player: Player with Bell) {
        asked += 1
        defer {
            cleaned += 1
        }
        heard = player.Bell.toll(1)
        pulls += 1
    }
}
";

/// The mod built, its players' pack (bodies that carry `Bell`) and the session they
/// boot in, with Ada joined and her body there.
struct Rig {
    _session: Session,
    _tmp: tempfile::TempDir,
    server: Server,
    ada: Client,
    body: u64,
    rate: u32,
}

/// 166's mod: `Bell` on the bodies, `Lever` the world's.
fn rig() -> Rig {
    rig_of(
        &[LEVER],
        &[("bell.pta", BELL_PTA), ("lever.pta", LEVER_PTA)],
    )
}

/// 167's mod: `Target` on its prefab, `Spawner` (as `spawner`) the world's.
fn spawn_rig(spawner: &str) -> Rig {
    rig_of(
        &[SPAWNER],
        &[("target.pta", TARGET_PTA), ("spawner.pta", spawner)],
    )
}

/// The mod of `scripts`, with `world` its world's components, built beside a players'
/// pack whose bodies carry `Bell`, served, and Ada joined with her body there.
fn rig_of(world_components: &[&str], scripts: &[(&str, &str)]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(
        &dir,
        "data/scope_components/world.ron",
        &world(world_components),
    );
    // `Target`'s prefab, for the mod that has `Target`.
    if scripts.iter().any(|(n, _)| *n == "target.pta") {
        support::write(&dir, "data/archetypes/target.ron", TARGET_RON);
    }
    for (name, text) in scripts {
        support::write(&dir, &format!("scripts/{name}"), text);
    }
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let parts: &[&str] = if scripts.iter().any(|(n, _)| *n == "bell.pta") {
        &[BELL, BELL_PUBLIC]
    } else {
        &[]
    };
    player_pack(&tmp.path().join(PACK), PACK, parts, true);
    let mut server = serve(&dir, &tmp.path().join(PACK));
    let rate = support::tick_rate(&mut server);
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
    Rig {
        _session: session,
        _tmp: tmp,
        server,
        ada,
        body: body.expect("ada's body"),
        rate,
    }
}

fn serve(dir: &Path, pack: &Path) -> Server {
    let booted = ModTest::at(dir)
        .with_dev_mod(pack)
        .boot()
        .expect("the mods boot");
    booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

/// The entity carrying part `key`.
fn carrier(server: &mut Server, key: &'static str) -> u64 {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .find(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the part's carrier")
}

/// `Lever`'s synced vars: (asked, heard, cleaned).
fn lever(server: &mut Server) -> (i64, i64, i64) {
    let c = carrier(server, LEVER);
    let b = support::part(server, c, LEVER_PUBLIC);
    let at = &mut 0;
    (
        support::int_at(&b, at),
        support::int_at(&b, at),
        support::int_at(&b, at),
    )
}

/// `Bell`'s `tolls` on `body`.
fn tolls(server: &mut Server, body: u64) -> i64 {
    let b = support::part(server, body, BELL_PUBLIC);
    support::int_at(&b, &mut 0)
}

impl Rig {
    /// Ticks until `Lever` reads `want`, at most `limit`: whether it did.
    fn until_lever(&mut self, want: (i64, i64, i64), limit: u32) -> bool {
        for _ in 0..=limit {
            if lever(&mut self.server) == want {
                return true;
            }
            self.server.step_with(&mut [&mut self.ada], 1).unwrap();
        }
        false
    }
}

/// 166: the lever's handler calls the bell on Ada's body, which waits twice; the
/// handler waits with it as one task (its own and the bell's, keyed to each other),
/// and wakes with the answer once the bell has tolled twice.
#[test]
fn a_call_on_another_entitys_waiting_function_makes_the_caller_wait() {
    let mut r = rig();
    assert!(
        r.until_lever((1, 0, 0), 2 * r.rate),
        "the lever asked: {:?}",
        lever(&mut r.server)
    );
    let calls = support::tasks(&mut r.server, MOD);
    assert_eq!(
        calls.len(),
        2,
        "the caller's task and the bell's: {calls:?}"
    );
    let owner = support::durable(&mut r.server, r.body);
    assert!(
        calls.iter().any(|(o, _)| *o == owner),
        "the bell's task is on Ada's body: {calls:?}"
    );
    // A second in: one toll, and the caller still waiting.
    let rate = r.rate;
    r.server
        .step_with(&mut [&mut r.ada], rate + rate / 4)
        .unwrap();
    assert_eq!(tolls(&mut r.server, r.body), 1);
    assert_eq!(lever(&mut r.server), (1, 0, 0), "still waiting");
    // Another: the answer, and the handler's end.
    assert!(
        r.until_lever((1, 2, 1), 2 * r.rate),
        "the caller woke with the answer: {:?}",
        lever(&mut r.server)
    );
    assert_eq!(tolls(&mut r.server, r.body), 2);
    assert!(support::tasks(&mut r.server, MOD).is_empty(), "both ended");
    let problems = support::problems(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");
}

/// 166: removing `Bell` from Ada's body while it tolls stops every part of the call:
/// the bell's task ends with its component, the waiting handler is cancelled with it,
/// its `defer` runs, and it never hears an answer.
#[test]
fn removing_the_component_a_waiting_call_runs_in_cancels_the_caller() {
    let mut r = rig();
    assert!(
        r.until_lever((1, 0, 0), 2 * r.rate),
        "the lever asked: {:?}",
        lever(&mut r.server)
    );
    assert_eq!(support::tasks(&mut r.server, MOD).len(), 2);
    let body = r.body;
    r.server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(body).unwrap();
            let mut bag = world
                .get_component_mut::<manifold_engine::DynComponents>(e)
                .expect("the body's components");
            for key in [BELL, BELL_PUBLIC] {
                bag.remove(patina_manifold::decls::type_id(key));
            }
        })
        .unwrap();
    assert!(
        r.until_lever((1, 0, 1), 3 * r.rate),
        "the caller was cancelled and cleaned up: {:?}",
        lever(&mut r.server)
    );
    let rate = r.rate;
    r.server.step_with(&mut [&mut r.ada], 2 * rate).unwrap();
    assert_eq!(lever(&mut r.server), (1, 0, 1), "and never answered");
    assert!(support::tasks(&mut r.server, MOD).is_empty(), "both ended");
}

/// `Spawner`'s synced vars: (spawned, asked).
fn spawner(server: &mut Server) -> (i64, i64) {
    let c = carrier(server, SPAWNER);
    let b = support::part(server, c, SPAWNER_PUBLIC);
    let at = &mut 0;
    (support::int_at(&b, at), support::int_at(&b, at))
}

/// The entities carrying `Target`, each with its `marks`.
fn targets(server: &mut Server) -> Vec<(u64, i64)> {
    let id = patina_manifold::decls::type_id(TARGET_PUBLIC);
    let found: Vec<u64> = server
        .with_world(move |world| {
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
                .collect()
        })
        .unwrap();
    found
        .into_iter()
        .map(|e| {
            let b = support::part(server, e, TARGET_PUBLIC);
            (e, support::int_at(&b, &mut 0))
        })
        .collect()
}

/// 167: the spawner hands the entity it has just spawned to `arm`, another function,
/// whose `e.Target.mark(7)` gives nothing: held, it is made the next tick, once the
/// entity exists, as if written beside the spawn.
#[test]
fn a_call_on_a_just_spawned_entity_in_another_function_is_held() {
    let mut r = spawn_rig(SPAWNER_PTA);
    let rate = r.rate;
    for _ in 0..4 * rate {
        if targets(&mut r.server).iter().any(|(_, m)| *m == 7) {
            break;
        }
        r.server.step_with(&mut [&mut r.ada], 1).unwrap();
    }
    assert_eq!(spawner(&mut r.server).0, 1, "the spawner ran once");
    let found = targets(&mut r.server);
    assert_eq!(found.len(), 1, "one target: {found:?}");
    assert_eq!(found[0].1, 7, "its mark, made when it existed");
    let problems = support::problems(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(
        support::tasks(&mut r.server, MOD).is_empty(),
        "the held call ended"
    );
}

/// 167: what needs an answer from the entity in that function still fails the run,
/// at its line; a failed run spawns nothing. (A component's function on an entity
/// still to come says the entity has no such component yet: only a host call says
/// it was spawned in this run.)
#[test]
fn a_read_of_a_just_spawned_entity_in_another_function_still_fails() {
    let mut r = spawn_rig(&spawner_that_asks());
    let rate = r.rate;
    r.server.step_with(&mut [&mut r.ada], 3 * rate).unwrap();
    assert!(
        targets(&mut r.server).is_empty(),
        "a failed run spawns nothing"
    );
    let line = support::line_of(&spawner_that_asks(), "asked = e.Target.count()");
    let notices = support::notices(&mut r.server);
    assert!(
        notices.iter().any(
            |n| n.contains(&format!("failed at scripts/spawner.pta:{line}:"))
                && n.contains("the entity has no Target")
        ),
        "the run failed at the read: {notices:#?}"
    );
}
