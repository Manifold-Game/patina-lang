//! base-vitals' `Effects` in Patina (base-lib-3), loaded as the pack (its committed
//! component), used by a game's mod on another entity: `p.Effects.apply(effect, for:
//! 3s)` (the decided call, C2) puts the game's own effect on the user through the
//! engine's effects (patina-lang reach-1's `entity.apply_effect`, under base-vitals'
//! `gameplay.effect`). Its key is `base:effects` (K1).
//!
//! A use of the game's chiller puts its `chill` (a plain 5 s effect) on the user for
//! 3 s: the user's body then holds one effect instance, and after 3 s none.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, player_pack, write};

const FROST: &str = "patina-e2e-frost";
const PACK: &str = "patina-e2e-frost-things";

/// How many effect instances `entity` holds.
fn effects_on(server: &mut manifold_mod_test::Server, entity: u64) -> usize {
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

#[test]
fn a_game_puts_an_effect_on_a_player_through_base_effects() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(FROST);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{FROST}\"
name = \"{FROST}\"
display_name = \"{FROST}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"frost.component.wasm\"
data_format = 1

[deps]
base-vitals = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "data/effects/chill.ron",
        &format!("Effect(id: \"{FROST}:chill\", duration: For(\"5s\"))\n"),
    );
    write(
        &game,
        "scripts/chiller.pta",
        &format!(
            "// Chills whoever uses it, for 3 s, through the base library's Effects.
component Chiller {{
    let chill = @{FROST}:chill
    on use(user: Player) {{
        if let p: Player with Effects = user {{
            p.Effects.apply(chill, for: 3s)
        }}
    }}
}}
"
        ),
    );
    let base = base_packs(&["base-vitals"]);
    Session::open(&game, &base)
        .build()
        .expect("the chiller builds against base-vitals");

    let players = tmp.path().join(PACK);
    player_pack(
        &players,
        PACK,
        &["manifold-gameplay:stats", "base:effects"],
        false,
    );
    write(
        &players,
        "data/archetypes/chiller.ron",
        &format!(
            "Archetype(id: \"{PACK}:chiller\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{FROST}:chiller\": (),
        \"{FROST}:chiller--settings\": (),
    }})
"
        ),
    );
    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the chiller and base-vitals boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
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
    let at = support::position(&mut server, body);
    let chiller = support::spawn(&mut server, &format!("{PACK}:chiller"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    assert_eq!(effects_on(&mut server, body), 0);
    support::use_entity(&mut server, body, chiller);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        effects_on(&mut server, body),
        1,
        "chilled through base's Effects"
    );
    let rate = support::tick_rate(&mut server);
    server.step_with(&mut [&mut ada], 3 * rate + 10).unwrap();
    assert_eq!(
        effects_on(&mut server, body),
        0,
        "for 3 s, not the effect's 5"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
