//! base-vitals' `Health` in Patina (base-lib-2), loaded as the pack (its committed
//! component), used by a game's mod through `needs` (K2a), its `pub var current` read
//! through its getter (K2b) and its `pub event died` heard. `Health` is written on the
//! engine's damage pipeline (reach-1's `entity.damage`) and hears it through `Vitals`
//! (`on vitals.damaged`, `on vitals.died`). Its key is `base:health` (K1), which the
//! engine keys in the pack's namespace since E7.
//!
//! A training dummy carries the engine's damage receiver over `base:health`, 20 at
//! spawn. Each use reads what is left, then hurts it 8 through `health.hurt(…, by:)`:
//! 20, then 12, then 4, and the third use kills it, which the dummy hears as Health's
//! `died`, by the user.
//!
//! Ignored while base-vitals lacks the `gameplay.damage` permission its `Health.hurt`
//! needs (the engine checks each damage op against the mod's declared `uses`); run with
//! `--ignored` against a base whose base-vitals lists it and was rebuilt.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const ARENA: &str = "patina-e2e-arena";
const PACK: &str = "patina-e2e-arena-things";

#[test]
#[ignore = "base-vitals (base 31c15ad) doesn't list `gameplay.damage` in its \
            `[permissions] uses`, so the engine refuses Health's damage op; passes \
            against base-vitals built with it (batch I's report)"]
fn a_game_hurts_and_hears_base_vitals_health() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let arena = tmp.path().join(ARENA);
    write(
        &arena,
        "mod.toml",
        &format!(
            "[package]
id = \"{ARENA}\"
name = \"{ARENA}\"
display_name = \"{ARENA}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"arena.component.wasm\"
data_format = 1

[deps]
base-vitals = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &arena,
        "scripts/arena.pta",
        "// A training dummy: each use reads what Health has left, then hurts it.
component Dummy {
    needs health: Health
    sync var uses = 0
    sync var seen = 0
    sync var deaths = 0
    sync var by_other = 0
    on use(user: Entity) {
        uses += 1
        seen = round(health.current)
        health.hurt(8.0, by: user)
    }
    on health.died(by: Entity) {
        deaths += 1
        if by != entity { by_other += 1 }
    }
}
",
    );
    let base = base_packs(&["base-vitals"]);
    let mut session = Session::open(&arena, &base);
    session
        .build()
        .expect("the arena builds against base-vitals");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/dummy.ron",
        &format!(
            "Archetype(id: \"{PACK}:dummy\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"manifold-gameplay:stats\": (base: {{ \"base:max_health\": 20.0 }}),
        \"manifold-gameplay:damage-receiver\": (resource: \"base:health\",
            death: (corpse: Linger(ticks: 400), despawn: AfterCorpse)),
        \"base:health\": (),
        \"base:health--settings\": (),
        \"{ARENA}:dummy\": (),
        \"{ARENA}:dummy--public\": (),
    }})
"
        ),
    );

    let mut test = ModTest::at(&arena);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the arena and the base packs boot");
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
    let dummy = support::spawn(&mut server, &format!("{PACK}:dummy"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let public = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            dummy,
            &format!("{ARENA}:dummy--public"),
        ))
    };

    // Two hits: Health follows each through the pipeline's `damaged`.
    for _ in 0..2 {
        support::use_entity(&mut server, body, dummy);
        server.step_with(&mut [&mut ada], 4).unwrap();
    }
    let got = public(&mut server);
    assert_eq!(
        got,
        [2, 12, 0, 0],
        "20, then 12 left; problems: {:#?}",
        support::notices(&mut server)
    );
    // The third kills it: Health's `died`, by the user.
    support::use_entity(&mut server, body, dummy);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        public(&mut server),
        [3, 4, 1, 1],
        "4 left before the third hit, which killed it, by ada"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
