//! The engine calls patina-1.0's criterion 2 waited on, end to end in a headless
//! Manifold server [reach]:
//!
//! - `a_body_ends_its_effect_reads_its_stat_and_spawns_a_bug_with_values`:
//!   `entity.remove_effect` ends the effect `apply_effect` put on the body;
//!   `entity.stat(@patina-reach:max_health)` reads the body's stat (a stat of the
//!   mod's own), and the same of a thing with no stats reads `none`; and
//!   `world.spawn(@patina-reach:beetle, at:, with: Bug(speed: 2.5, hits: 3))`
//!   (TIER-2 D6) makes a
//!   thing that carries `Bug` from its first tick, the vars named as given and the
//!   rest as `Bug` declares them.
//! - `world_is_the_world_the_code_is_in_and_a_closed_world_is_none` (O8): a body's
//!   `world.WorldWatch` is its own world's, so once the body is sent into a crypt
//!   its visits count there; and once the crypt has closed, `crypt.WorldWatch?.mark()`
//!   is nothing, and the run goes on.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, home, player_pack, write};

const MOD: &str = "patina-reach";
const PACK: &str = "patina-e2e-reach";
const GUARD_PUBLIC: &str = "patina-reach:guard--public";
const BUG: &str = "patina-reach:bug";
const BUG_PUBLIC: &str = "patina-reach:bug--public";

fn manifest(deps: &str) -> String {
    format!(
        "[package]
id = \"{MOD}\"
name = \"{MOD}\"
display_name = \"Patina reach\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"patina_reach.component.wasm\"
data_format = 1
{deps}
[permissions]
uses = [\"world.manage\", \"gameplay.effect\", \"entity.others\", \"entity.spawn\"]

[runtime]
memory = \"scratch\"
"
    )
}

/// Each entity that carries part `key`, with its bytes.
fn carrying(server: &mut Server, key: &str) -> Vec<(u64, Vec<u8>)> {
    let id = patina_manifold::decls::type_id(key);
    server
        .with_world(move |world| {
            let mut found: Vec<(u64, Vec<u8>)> = world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter_map(|(e, bag)| bag.get_bytes(id).map(|b| (Entity(e).to_bits(), b.to_vec())))
                .collect();
            found.sort();
            found
        })
        .unwrap()
}

/// How many effect instances `entity` holds.
fn effects_on(server: &mut Server, entity: u64) -> usize {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_gameplay::effects::ActiveEffects>(
                    manifold_ecs::Entity::from_bits(entity).unwrap().0,
                )
                .map(|a| a.instances().len())
                .unwrap_or(0)
        })
        .unwrap()
}

/// A served session of the mod and the players' pack, with ada joined: her body.
fn serve(
    tmp: &std::path::Path,
    more: &[std::path::PathBuf],
) -> (Server, manifold_mod_test::Client, u64) {
    let mut test = ModTest::at(tmp.join(MOD));
    for dir in more {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|id| support::body_of(&mut server, id));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    (server, ada, body.expect("ada's body"))
}

// ---- remove_effect, stat, and spawn with first values ----------------------------------

const GUARD: &str = r#"// A spawned bug's state: two vars the spawn gives, one it doesn't.
component Bug {
    sync var speed = 1.0
    sync var hits = 0
    sync var lane = 7
}

// On every player's body: an effect put on and ended, a stat read, a bug spawned.
component Guard {
    sync var runs = 0
    sync var health = -1
    sync var unknown = -1
    sync var spawned = 0
    var bug: Entity? = none

    on every 1s {
        if world.players.count == 0 { return }
        runs += 1
        if runs == 1 {
            entity.apply_effect(@patina-reach:chill, for: 60s)
            bug = world.spawn(@patina-reach:beetle, at: entity.position, with: Bug(speed: 2.5, hits: 3))
            spawned = 1
        }
        if runs == 2 {
            health = round((entity.stat(@patina-reach:max_health) ?? -2.0) * 10.0)
            if let b = bug {
                unknown = if b.stat(@patina-reach:max_health) == none { 1 } else { 0 }
            }
        }
        if runs == 4 {
            entity.remove_effect(@patina-reach:chill)
        }
    }
}
"#;

#[test]
fn a_body_ends_its_effect_reads_its_stat_and_spawns_a_bug_with_values() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", &manifest(""));
    write(
        &dir,
        "data/effects/chill.ron",
        &format!("Effect(id: \"{MOD}:chill\", duration: For(\"60s\"))\n"),
    );
    write(
        &dir,
        "data/stats/health.ron",
        &format!("[\n    Stat(id: \"{MOD}:max_health\", base: 20.0, min: 1.0, max: 1000.0),\n]\n"),
    );
    // The thing the guard spawns: a place, and nothing of `Bug` until the spawn gives it.
    write(
        &dir,
        "data/archetypes/beetle.ron",
        &format!(
            "Archetype(id: \"{MOD}:beetle\", persistence: Session,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
    }})
"
        ),
    );
    write(&dir, "scripts/guard.pta", GUARD);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &[
            "patina-reach:guard",
            GUARD_PUBLIC,
            "\"manifold-gameplay:stats\": (base: { \"patina-reach:max_health\": 30.0 })",
        ],
        true,
    );
    let (mut server, mut ada, body) = serve(tmp.path(), &[]);
    let rate = support::tick_rate(&mut server);

    // Run 1: the effect is on, and the bug is spawned with its values.
    let mut on = 0;
    let mut bugs = Vec::new();
    for _ in 0..(3 * rate) {
        server.step_with(&mut [&mut ada], 1).unwrap();
        on = on.max(effects_on(&mut server, body));
        if bugs.is_empty() {
            bugs = carrying(&mut server, BUG_PUBLIC);
        }
    }
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "run 1 failed: {problems:#?}");
    assert_eq!(on, 1, "the effect was put on");
    assert_eq!(bugs.len(), 1, "one bug: {bugs:?}");
    let (bug, public) = &bugs[0];
    let mut at = 0;
    let speed = support::f64_at(public, &mut at);
    let hits = support::int_at(public, &mut at);
    let lane = support::int_at(public, &mut at);
    assert_eq!((speed, hits, lane), (2.5, 3, 7), "named vars as given, the rest declared");
    assert!(
        support::part_or_none(&mut server, *bug, BUG).is_some(),
        "the base part too: the bug carries `Bug`"
    );

    // Runs 2 to 6: the stat read, and the effect ended long before its 60 s.
    server.step_with(&mut [&mut ada], 4 * rate).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    assert_eq!(effects_on(&mut server, body), 0, "remove_effect ended it");
    let got = support::ints(&support::part(&mut server, body, GUARD_PUBLIC));
    let seen = format!("guard {got:?}");
    let [runs, health, unknown, spawned, ..] = got[..] else {
        panic!("four values: {seen}");
    };
    assert!(runs >= 5, "{seen}");
    assert_eq!(health, 300, "max health 30.0, the body's own: {seen}");
    assert_eq!(unknown, 1, "the bug has no stats: none: {seen}");
    assert_eq!(spawned, 1, "{seen}");
    server.shutdown().unwrap();
}

// ---- O8: the code's own world, and a closed world's component -----------------------

const WORLDS: &str = r#"// Every world's watch, on the world's own carrier.
component WorldWatch {
    var visits = 0
    var marks = 0

    pub fn visit() { visits += 1 }
    pub fn mark() { marks += 1 }
    pub fn visits_count() -> int => visits
    pub fn marks_count() -> int => marks
}

// On every player's body: its own world's watch visited each second; a crypt opened,
// the body sent there, the crypt closed and, once closed, asked for nothing.
component Guard {
    var home: WorldSpace? = none
    var crypt: WorldSpace? = none
    sync var runs = 0
    sync var home_visits = 0
    sync var crypt_visits = 0
    sync var marks = 0
    sync var after_close = 0

    on every 1s {
        runs += 1
        world.WorldWatch.visit()
        if runs == 1 {
            home = world.space
            crypt = realm.open_world(@patina-reach:crypt)
            return
        }
        if let w = crypt {
            if runs == 3 {
                for p in world.players { p.send_to(w) }
            }
            if runs == 6 {
                w.WorldWatch?.mark()
            }
            if runs == 8 {
                crypt_visits = w.WorldWatch.visits_count()
                marks = w.WorldWatch.marks_count()
                if let h = home { home_visits = h.WorldWatch.visits_count() }
                w.close()
            }
            if runs >= 24 && after_close == 0 && !w.is_open {
                w.WorldWatch?.mark()
                after_close = runs
            }
        }
    }
}
"#;

#[test]
fn world_is_the_world_the_code_is_in_and_a_closed_world_is_none() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", &manifest(""));
    write(
        &dir,
        "data/world_kinds/crypt.ron",
        &format!("WorldKind(id: \"{MOD}:crypt\", lifetime: Instance, open: OnDemand)\n"),
    );
    write(
        &dir,
        "data/scope_components/every_world.ron",
        &format!(
            "ScopeComponents(id: \"{MOD}:every-world\", scope: World, components: [\"{MOD}:world_watch\"])\n"
        ),
    );
    write(&dir, "scripts/worlds.pta", WORLDS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(
        &tmp.path().join(PACK),
        PACK,
        &["patina-reach:guard", GUARD_PUBLIC],
        true,
    );
    let (mut server, mut ada, body) = serve(tmp.path(), &[]);
    let rate = support::tick_rate(&mut server);
    server.step_with(&mut [&mut ada], 30 * rate).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "no run failed: {problems:#?}");
    let got = support::ints(&support::part(&mut server, body, GUARD_PUBLIC));
    let seen = format!("guard {got:?}");
    eprintln!("O8: {seen}");
    let [runs, home_visits, crypt_visits, marks, after_close, ..] = got[..] else {
        panic!("five values: {seen}");
    };
    assert!(runs >= 25, "{seen}");
    // Runs 1 to 3 (or 4, as the move lands) at home; the rest up to 8 in the crypt.
    assert!((3..=4).contains(&home_visits), "{seen}");
    assert!(crypt_visits >= 4, "the body's own world was the crypt: {seen}");
    assert_eq!(home_visits + crypt_visits, 8, "{seen}");
    assert_eq!(marks, 1, "marked while open: {seen}");
    assert!(after_close >= 24, "the closed crypt's `?.` was nothing: {seen}");
    server.shutdown().unwrap();
}
