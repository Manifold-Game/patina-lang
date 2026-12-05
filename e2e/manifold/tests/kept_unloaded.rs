//! A kept thing whose offering mod is no longer loaded (docs/decisions.md, "A thing is
//! kept"): it still reads as kept, and a call on it fails at the call.
//!
//! Three mods and a pack: the contract (`patina-kept-heater`, `pub trait Warm`), the
//! offerer (`patina-kept-coal`, `Coal: Warm`) and the keeper (`patina-kept-keeper`,
//! the world's `Keep`, which keeps the first `Warm` it finds when the first player
//! joins). The pack's brazier carries the coal. Saved, then loaded with the coal mod
//! left out and the brazier without its parts: the next join finds the thing kept
//! (its entity is there) and starts a task whose call on it fails at the call, in the
//! engine's `missing` answer's words.
//!
//! What the engine must do: keep a saved entity whose archetype named an unloaded
//! mod's component (the entity loads, its lasting id resolves), and answer a call on
//! an offer no loaded component has with `call-error::missing`. The scripts build in
//! `crates/patina-db/tests/kept_thing_unloaded.rs::the_end_to_end_mods_build`.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, home, ints, player_pack, write};

const HEATER: &str = "patina-kept-heater";
const COAL: &str = "patina-kept-coal";
const KEEPER: &str = "patina-kept-keeper";
const PACK: &str = "patina-kept-pack";
const KEEP: &str = "patina-kept-keeper:keep";
const KEEP_PUBLIC: &str = "patina-kept-keeper:keep--public";

fn a_mod(dir: &std::path::Path, id: &str, deps: &str, script: &str) {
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
wasm = \"{}.component.wasm\"
data_format = 1

[deps]
{deps}
[runtime]
memory = \"scratch\"
",
            id.replace('-', "_")
        ),
    );
    write(dir, "scripts/main.pta", script);
}

/// The pack's brazier: saved with the world, carrying the coal's parts while the
/// coal mod is loaded.
fn brazier(pack: &std::path::Path, with_coal: bool) {
    let coal = if with_coal {
        format!("        \"{COAL}:coal\": (),\n        \"{COAL}:coal--public\": (),\n")
    } else {
        String::new()
    };
    write(
        pack,
        "data/archetypes/brazier.ron",
        &format!(
            "Archetype(id: \"{PACK}:brazier\", persistence: Saved,
    components: {{
        \"manifold-sim:position\": (),
{coal}    }})
"
        ),
    );
}

/// The entity carrying `Keep`: the world's.
fn keep_carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(KEEP);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(manifold_ecs::Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
        .expect("the world's carrier")
}

/// `Keep`'s synced vars: joins, seen and warmed.
fn keep(server: &mut Server) -> Vec<i64> {
    let carrier = keep_carrier(server);
    ints(&support::part(server, carrier, KEEP_PUBLIC))
}

fn serve(tmp: &std::path::Path, coal: bool) -> Server {
    let mut booted = ModTest::at(tmp.join(KEEPER)).with_dev_mod(tmp.join(HEATER));
    if coal {
        booted = booted.with_dev_mod(tmp.join(COAL));
    }
    booted
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot")
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

#[test]
fn a_thing_kept_past_its_offerers_mod_reads_as_kept_and_its_call_fails() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let heater = tmp.path().join(HEATER);
    a_mod(
        &heater,
        HEATER,
        "",
        include_str!("kept_unloaded/heater.pta"),
    );
    let coal = tmp.path().join(COAL);
    a_mod(
        &coal,
        COAL,
        &format!("{HEATER} = \"^0.1\"\n"),
        include_str!("kept_unloaded/coal.pta"),
    );
    let keeper = tmp.path().join(KEEPER);
    a_mod(
        &keeper,
        KEEPER,
        &format!("{HEATER} = \"^0.1\"\n"),
        include_str!("kept_unloaded/keeper.pta"),
    );
    write(
        &keeper,
        "data/scope_components/world.ron",
        &format!(
            "ScopeComponents(\n    id: \"{KEEPER}:world\",\n    scope: World,\n    components: [\"{KEEP}\"],\n)\n"
        ),
    );
    Session::open(&heater, &[])
        .build()
        .expect("the heater builds");
    Session::open(&coal, std::slice::from_ref(&heater))
        .build()
        .expect("the coal builds against it");
    Session::open(&keeper, std::slice::from_ref(&heater))
        .build()
        .expect("the keeper builds against it");
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    brazier(&pack, true);

    // With the coal loaded: a brazier, and the first join keeps its coal.
    let mut server = serve(tmp.path(), true);
    support::spawn(
        &mut server,
        &format!("{PACK}:brazier"),
        glam::Vec3::new(2.0, 1.0, 2.0),
    );
    server.step(2).unwrap();
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 60).unwrap();
    assert_eq!(keep(&mut server), [1, 0, 0], "one join, the thing kept");
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:#?}");
    drop(ada);
    server.shutdown().unwrap();

    // Loaded without the coal mod: the thing reads as kept, and the call fails.
    brazier(&pack, false);
    let mut server = serve(tmp.path(), false);
    let mut ada = server.join("ada").expect("ada joins again");
    server.step_with(&mut [&mut ada], 240).unwrap();
    assert_eq!(
        keep(&mut server),
        [2, 2, 0],
        "the second join reads the thing as kept; its call warmed nothing"
    );
    let notices = support::notices(&mut server);
    assert!(
        notices
            .iter()
            .any(|n| n.contains("the thing is gone, or no longer offers it")),
        "the call failed at the call: {notices:#?}"
    );
    server.shutdown().unwrap();
}
