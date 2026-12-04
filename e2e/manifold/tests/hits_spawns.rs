//! The owner's decisions 6 and 7 (2026-12-04), end to end in a headless Manifold
//! server [hits-spawns]:
//!
//! - `a_spawn_gives_two_components_their_first_values` (decision 7):
//!   `world.spawn(@patina-hits:beetle, at:, with: [Bug(speed: 2.5, hits: 3),
//!   Glow(level: 4)])` makes a thing that carries both from its first tick, each
//!   with the vars named as given and the rest as it declares them.
//! - `a_traced_hit_names_the_region_of_the_rig_by_its_key` (decision 6): a server
//!   trace down through base-creatures' boar meets its hit volumes, and the hit's
//!   `region` is the key of the region it landed on (`@base:body`, …), as the boar's
//!   model names it in `body_regions`.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, home, player_pack, write};

const MOD: &str = "patina-hits";
const PACK: &str = "patina-e2e-hits";
const BUG_PUBLIC: &str = "patina-hits:bug--public";
const GLOW_PUBLIC: &str = "patina-hits:glow--public";
const HUNTER_PUBLIC: &str = "patina-hits:hunter--public";

fn manifest(deps: &str) -> String {
    format!(
        "[package]
id = \"{MOD}\"
name = \"{MOD}\"
display_name = \"Patina hits\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"patina_hits.component.wasm\"
data_format = 1
{deps}
[permissions]
uses = [\"world.manage\", \"entity.others\", \"entity.spawn\"]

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

/// A served session of the mod, the base packs `base` and the players' pack, with
/// ada joined: her body.
fn serve(
    tmp: &std::path::Path,
    base: &[std::path::PathBuf],
) -> (Server, manifold_mod_test::Client, u64) {
    let mut test = ModTest::at(tmp.join(MOD));
    for dir in base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut options = ServeOptions::default()
        .development()
        .saves_in(tmp.join("saves"))
        .fill_block(format!("{PACK}:floor"));
    if !base.is_empty() {
        // The boar's model, so the server poses its hit volumes.
        options = options.with_model_catalog();
    }
    let mut server = booted.serve_with(options).expect("a development session");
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

// ---- decision 7: a spawn with a list of components ----------------------------------

const SPAWNS: &str = r#"// A spawned bug's two components: vars the spawn gives, and ones it doesn't.
component Bug {
    sync var speed = 1.0
    sync var hits = 0
    sync var lane = 7
}

component Glow {
    sync var level = 1
    sync var tint = 9
}

// On every player's body: a bug spawned with both, once.
component Guard {
    sync var runs = 0
    var bug: Entity? = none

    on every 1s {
        if world.players.count == 0 { return }
        runs += 1
        if runs == 1 {
            bug = world.spawn(@patina-hits:beetle, at: entity.position,
                with: [Bug(speed: 2.5, hits: 3), Glow(level: 4)])
        }
    }
}
"#;

#[test]
fn a_spawn_gives_two_components_their_first_values() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", &manifest(""));
    // The thing the guard spawns: a place, and nothing of `Bug` or `Glow` until the
    // spawn gives them.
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
    write(&dir, "scripts/spawns.pta", SPAWNS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(
        &tmp.path().join(PACK),
        PACK,
        &["patina-hits:guard", "patina-hits:guard--public"],
        true,
    );
    let (mut server, mut ada, _body) = serve(tmp.path(), &[]);
    let rate = support::tick_rate(&mut server);

    // The first tick the bug is seen, it carries both, with their first values.
    let mut first = None;
    for _ in 0..(3 * rate) {
        server.step_with(&mut [&mut ada], 1).unwrap();
        let bugs = carrying(&mut server, BUG_PUBLIC);
        if !bugs.is_empty() {
            first = Some((bugs, carrying(&mut server, GLOW_PUBLIC)));
            break;
        }
    }
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "the spawn failed: {problems:#?}");
    let (bugs, glows) = first.expect("the bug was spawned");
    assert_eq!(bugs.len(), 1, "one bug: {bugs:?}");
    assert_eq!(glows.len(), 1, "one glow, on the same tick: {glows:?}");
    assert_eq!(bugs[0].0, glows[0].0, "the bug carries both");

    let mut at = 0;
    let public = &bugs[0].1;
    let speed = support::f64_at(public, &mut at);
    let hits = support::int_at(public, &mut at);
    let lane = support::int_at(public, &mut at);
    assert_eq!(
        (speed, hits, lane),
        (2.5, 3, 7),
        "Bug: named as given, the rest declared"
    );
    let glow = support::ints(&glows[0].1);
    assert_eq!(glow[..2], [4, 9], "Glow: named as given, the rest declared");
    server.shutdown().unwrap();
}

// ---- decision 6: a hit's region by its key ------------------------------------------

const HUNTER: &str = r#"// On every player's body: a boar spawned four metres north, then each second a
// trace down through it, counting what the hits name.
component Hunter {
    sync var runs = 0
    sync var met = 0
    sync var keyed = 0
    sync var known = 0
    sync var other = 0
    var boar: Entity? = none

    on every 1s {
        if world.players.count == 0 { return }
        runs += 1
        if runs == 1 {
            boar = world.spawn(@base:boar, at: entity.position + 4m * .north)
            return
        }
        if let b = boar {
            let from = b.position + 3m * .up
            if let h = world.trace(from: from, to: from + 3.2m * .down, hits: .entities) {
                if let e = h.entity {
                    if e == b { met += 1 }
                }
                if let r = h.region {
                    keyed += 1
                    if r == @base:head || r == @base:body || r == @base:legs {
                        known += 1
                    } else {
                        other += 1
                    }
                }
            }
        }
    }
}
"#;

#[test]
fn a_traced_hit_names_the_region_of_the_rig_by_its_key() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(
        &dir,
        "mod.toml",
        &manifest("\n[deps]\nbase-creatures = \"^0.1\"\n"),
    );
    write(&dir, "scripts/hunter.pta", HUNTER);
    let base = support::base_packs(&["base-creatures"]);
    let mut session = Session::open(&dir, &base);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles against base-creatures: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &["patina-hits:hunter", HUNTER_PUBLIC], true);
    support::players_on_base(&pack, &[]);
    let (mut server, mut ada, body) = serve(tmp.path(), &base);
    let rate = support::tick_rate(&mut server);
    server.step_with(&mut [&mut ada], 8 * rate).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "no run failed: {problems:#?}");
    let got = support::ints(&support::part(&mut server, body, HUNTER_PUBLIC));
    let seen = format!("hunter {got:?}");
    eprintln!("hit regions: {seen}");
    let [runs, met, keyed, known, other, ..] = got[..] else {
        panic!("five values: {seen}");
    };
    assert!(runs >= 6, "{seen}");
    assert!(met >= 3, "the traces met the boar: {seen}");
    assert_eq!(keyed, met, "every hit on the boar named its region: {seen}");
    assert_eq!(
        known, keyed,
        "a region of the boar's model, by its key: {seen}"
    );
    assert_eq!(other, 0, "{seen}");
    server.shutdown().unwrap();
}
