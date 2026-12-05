//! Round 3, names, end to end: a game that depends on two mods that both declare a
//! `pub enum Mood` names each by its mod (`patina_e2e_moods_one.Mood`, the id's `-`
//! written `_`), and its calls into each are accepted at load and run: the mod holds
//! one's `Mood` as `patina-e2e-moods-one.Mood`, and spells it to the engine as `one`
//! does [X1; the owner's decisions, 2026-12-04].
//!
//! The same scripts build in `crates/patina-db/tests/qualified_names.rs`
//! (`the_e2e_scripts_build`).

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

const ONE: &str = "patina-e2e-moods-one";
const TWO: &str = "patina-e2e-moods-two";
const GAME: &str = "patina-e2e-moody";
const PACK: &str = "patina-e2e-moody-holders";

const ONE_SCRIPT: &str = "pub enum Mood { calm, cross }

pub component Heart {
    sync var felt = 0

    pub fn feel(m: Mood) {
        if m == .cross { felt += 10 } else { felt += 1 }
    }
}
";

const TWO_SCRIPT: &str = "pub enum Mood { glad, sad, mad }

pub component Soul {
    sync var felt = 0

    pub fn feel(m: Mood) {
        if m == .mad { felt += 100 } else { felt += 1 }
    }
}
";

const GAME_SCRIPT: &str = "import patina_e2e_moods_two.Mood as Feeling

component Moody {
    needs heart: Heart
    needs soul: Soul
    sync var uses = 0

    on use(user: Entity) {
        uses += 1
        heart.feel(patina_e2e_moods_one.Mood.cross)
        heart.feel(.calm)
        let f: Feeling = Feeling.mad
        soul.feel(f)
    }
}
";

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

#[test]
fn a_type_two_dependencies_share_is_named_by_its_mod_and_crosses_a_call() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let one = tmp.path().join(ONE);
    a_mod(&one, ONE, "", ONE_SCRIPT);
    let two = tmp.path().join(TWO);
    a_mod(&two, TWO, "", TWO_SCRIPT);
    let game = tmp.path().join(GAME);
    a_mod(
        &game,
        GAME,
        &format!("{ONE} = \"^0.1\"\n{TWO} = \"^0.1\"\n"),
        GAME_SCRIPT,
    );
    Session::open(&one, &[]).build().expect("one builds");
    Session::open(&two, &[]).build().expect("two builds");
    Session::open(&game, &[one.clone(), two.clone()])
        .build()
        .expect("the game builds against both");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/desk.ron",
        &format!(
            "Archetype(id: \"{PACK}:desk\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{GAME}:moody\": (),
        \"{GAME}:moody--public\": (),
        \"{ONE}:heart\": (),
        \"{ONE}:heart--public\": (),
        \"{TWO}:soul\": (),
        \"{TWO}:soul--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&game)
        .with_dev_mod(&one)
        .with_dev_mod(&two)
        .with_dev_mod(&players)
        .boot()
        .expect("the three mods boot: the calls' signatures agree");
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
    let desk = support::spawn(&mut server, &format!("{PACK}:desk"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, desk);
    server.step_with(&mut [&mut ada], 4).unwrap();
    // One's heart: `.cross` then `.calm`, each one's own case.
    let heart = ints(&support::part(
        &mut server,
        desk,
        &format!("{ONE}:heart--public"),
    ));
    assert_eq!(heart, [11], "one's heart felt its own cases");
    // Two's soul: `.mad`, through the import's name for two's `Mood`.
    let soul = ints(&support::part(
        &mut server,
        desk,
        &format!("{TWO}:soul--public"),
    ));
    assert_eq!(soul, [100], "two's soul felt its own case");
    let moody = ints(&support::part(
        &mut server,
        desk,
        &format!("{GAME}:moody--public"),
    ));
    assert_eq!(moody, [1], "the game's use ran once");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
