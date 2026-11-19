//! N06 (the engine's D07) in a headless Manifold server: a Patina mod's declarations
//! (v16) claim the payload shapes it was built against, and the engine checks them at
//! load.
//!
//! - The claims are the engine's own: the hash the compiler read from the contract
//!   for `host-events` is the one the engine's build has compiled in
//!   (`PAYLOAD_SHAPES`), and the mod loads and runs.
//! - A mod built against another shape of a payload it reads is refused at load,
//!   naming the payload, instead of misreading its bytes: the same component with
//!   that one hash changed (same length, so the module is otherwise the same).

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-claims";
const PACK: &str = "patina-claims-pack";
const COUNT: &str = "patina-claims:count";

const MOD_TOML: &str = r#"[package]
id = "patina-claims"
name = "patina-claims"
display_name = "Patina payload claims"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_claims.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const WORLD: &str = r#"ScopeComponents(
    id: "patina-claims:world",
    scope: World,
    components: ["patina-claims:count"],
)
"#;

/// A world component that hears a host event: its handler system takes the
/// `host-events` records.
const SRC: &str = "component Count {
    var joins = 0

    on player_joined(player: Player) {
        joins += 1
    }
}
";

fn options(tmp: &std::path::Path) -> ServeOptions {
    ServeOptions::default()
        .development()
        .saves_in(tmp.join("saves"))
        .fill_block(format!("{PACK}:floor"))
}

/// A player joins and the world settles.
fn join(server: &mut Server) -> manifold_mod_test::Client {
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada
            .player_id()
            .and_then(|p| support::body_of(server, p))
            .is_some()
        {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step(40).unwrap();
    ada
}

/// `Count.joins` on the world's carrier, if a carrier holds it.
fn joins(server: &mut Server) -> Option<i64> {
    let id = patina_manifold::decls::type_id(COUNT);
    let carrier = server
        .with_world(move |world| {
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .find(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()?;
    Some(support::first_int(server, carrier, COUNT))
}

#[test]
fn a_mod_loads_on_its_claims_and_is_refused_on_a_shape_the_engine_does_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(&dir, "data/scope_components/world.ron", WORLD);
    support::write(&dir, "scripts/count.pta", SRC);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);

    // The claim is the engine's own hash for the payload.
    let shape = manifold_mod_types::payload_claims::PAYLOAD_SHAPES
        .iter()
        .find(|s| s.schema == "host-events")
        .expect("the engine's host-events shape");
    let component = session.component();
    let bytes = std::fs::read(&component).unwrap();
    let hash = shape.hash.as_bytes();
    let at: Vec<usize> = bytes
        .windows(hash.len())
        .enumerate()
        .filter(|(_, w)| *w == hash)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(at.len(), 1, "the declarations claim `host-events` once");

    // It loads and runs.
    let booted = ModTest::at(dir.clone())
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
        .expect("the mod boots on its claims");
    let mut server = booted.serve_with(options(tmp.path())).expect("a session");
    let ada = join(&mut server);
    assert_eq!(joins(&mut server), Some(1), "the handler ran");
    assert!(
        support::problems(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );
    drop(ada);
    server.shutdown().unwrap();

    // Built against another shape of `host-events`: one hex digit of the claim's
    // hash changed.
    let mut other = bytes.clone();
    let last = at[0] + hash.len() - 1;
    other[last] = if other[last] == b'0' { b'1' } else { b'0' };
    std::fs::write(&component, &other).unwrap();
    let refused = match ModTest::at(dir.clone())
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
    {
        Err(e) => format!("boot: {e:?}"),
        Ok(booted) => match booted.serve_with(options(tmp.path())) {
            Err(e) => format!("serve: {e:?}"),
            Ok(mut server) => {
                let ada = join(&mut server);
                let said = format!(
                    "served, joins {:?}, notices {:#?}",
                    joins(&mut server),
                    support::notices(&mut server)
                );
                drop(ada);
                server.shutdown().unwrap();
                said
            }
        },
    };
    assert!(
        refused.contains("host-events") && !refused.contains("joins Some(1)"),
        "the engine refuses the mod, naming the payload: {refused}"
    );
    std::fs::write(&component, &bytes).unwrap();
}
