//! gaps-optionals in a headless Manifold server: what the engine does with the
//! decided forms the compiler took on, one mod written here.
//!
//! - C2: an entity is asked for a component it may not carry: `player.Purse?.add(1)`,
//!   `if let purse = player.Purse`, and the world's carrier asked for one it lacks
//!   (`patina.has.<Component>`, the engine's part read);
//! - M1: a var keeps a component on a thing (`var kept: Purse? = none`), saved as an
//!   `Entity?` is, and is called through;
//! - F11: an optional chain gives an optional (`kept?.total() ?? -1`);
//! - A3: a case that carries no values compares with `==` beside one that does.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-optionals";
const PACK: &str = "patina-optionals-pack";

const MOD_TOML: &str = r#"[package]
id = "patina-optionals"
name = "patina-optionals"
display_name = "Patina optional chains and asked components"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_optionals.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const WORLD: &str = r#"ScopeComponents(
    id: "patina-optionals:world",
    scope: World,
    components: ["patina-optionals:pool"],
)
"#;

const SCRIPT: &str = "enum Reason { gone, poor(need: int) }

// On every player's body.
component Purse {
    sync var coins = 0

    pub fn add(n: int) {
        coins += n
    }

    pub fn total() -> int => coins
}

// On the world's carrier, which carries no purse.
component Pool {
    sync var asked = 0
    sync var missing = 0
    sync var chained = 0
    sync var compared = 0
    var kept: Purse? = none

    on player_joined(player: Player) {
        player.Purse?.add(1)
        if let purse = player.Purse {
            purse.add(10)
            asked += 1
        }
        if let mine = entity.Purse {
            asked += 100
        } else {
            missing += 1
        }
        kept = player.Purse?
        if let k = kept {
            k.add(100)
        }
        chained = kept?.total() ?? -1
        let r: Reason = if asked == 1 { .gone } else { .poor(3) }
        if r == .gone {
            compared = 1
        }
    }
}
";

const PARTS: &[&str] = &["patina-optionals:purse", "patina-optionals:purse--public"];

/// The world's carrier: the entity carrying `Pool`.
fn carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id("patina-optionals:pool");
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

#[test]
fn asked_components_kept_components_and_optional_chains_on_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(&dir, "data/scope_components/world.ron", WORLD);
    support::write(&dir, "scripts/optionals.pta", SCRIPT);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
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
    server.step(40).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");

    // The body's purse: `?.add(1)`, the `if let`'s `add(10)` and the kept one's
    // `add(100)`, each because it carries one.
    let purse = support::part(&mut server, body, "patina-optionals:purse--public");
    let mut at = 0;
    assert_eq!(support::int_at(&purse, &mut at), 111, "{purse:?}");

    // The world's carrier: asked once for the player's purse, and found none of its
    // own; the chain gave the kept purse's total (not `-1`); `.gone` compared.
    let carrier = carrier(&mut server);
    let pool = support::part(&mut server, carrier, "patina-optionals:pool--public");
    let mut at = 0;
    let asked = support::int_at(&pool, &mut at);
    let missing = support::int_at(&pool, &mut at);
    let chained = support::int_at(&pool, &mut at);
    let compared = support::int_at(&pool, &mut at);
    assert_eq!((asked, missing, compared), (1, 1, 1), "{pool:?}");
    assert!(chained >= 0, "the kept purse was there: {chained}");
    server.shutdown().unwrap();
}
