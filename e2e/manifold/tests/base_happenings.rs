//! base-quests' happenings stream in Patina (base-lib-4), loaded as the pack, used by
//! a game's mod: the game's realm component hears base's `realm.happened` (a
//! dependency's realm event, K7), and the game reports with `realm.report(player,
//! key:, amount:)`, a call of base's `Happenings.report` on the realm the player is in
//! (K7). Its key is `base:happenings` (K1).
//!
//! A use of the game's visitor reports 2 visits for the user: the realm's tally hears
//! `.reported(@patina-e2e-tally:tag/visits, 2)`, a summed raise keyed by a tag the
//! game's data declares (Q11), which the game's handler of a
//! dependency's event must be marked to hear (base-lib-4's fix). A use of its caller
//! tells a kill, a plain raise: heard too. A block ada places and breaks is heard on
//! her body (E16), and so is a hill (a trigger volume the engine watches) placed where
//! she stands (item 657); base's stream tells her realm each.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const TALLY: &str = "patina-e2e-tally";
const PACK: &str = "patina-e2e-tally-things";

#[test]
fn a_game_hears_and_reports_to_base_happenings() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(TALLY);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{TALLY}\"
name = \"{TALLY}\"
display_name = \"{TALLY}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"tally.component.wasm\"
data_format = 1

[deps]
base-quests = \"^0.3\"
base-player = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "data/scope_components/realm.ron",
        &format!(
            "// On the default realm's carrier: base's stream, and the game's tally of it.
ScopeComponents(id: \"{TALLY}:realm\", scope: Realm(\"manifold:default\"),
    components: [\"base:happenings\", \"{TALLY}:tally\"])
"
        ),
    );
    write(
        &game,
        "scripts/tally.pta",
        "// On the realm's carrier: counts what base's stream says was reported.
component Tally {
    sync var reported = 0
    sync var heard = 0
    sync var placed = 0
    sync var broken = 0
    sync var entered = 0
    on realm.happened(player: Player, what: Happened) {
        heard += 1
        match what {
            .reported(key, amount) where key == @patina-e2e-tally:tag/visits => {
                reported += amount
            }
            .placed(block, amount) => { placed += amount }
            .broken(block, amount) => { broken += amount }
            .entered(zone, amount) where zone == @patina-e2e-tally:hill => {
                entered += amount
            }
            else => {}
        }
    }
}

// Tells the realm a kill (a case with no summed value, so a plain raise): a probe
// of where a report is lost.
component Caller {
    on use(user: Player) {
        user.realm.Happenings.tell(user, what: .killed(@base:player))
    }
}

// Reports 2 visits for whoever uses it, on the realm they are in.
component Visitor {
    sync var visits = 0
    on use(user: Player) {
        visits += 1
        realm.report(user, key: @patina-e2e-tally:tag/visits, amount: 2)
    }
}
",
    );
    // A zone: a trigger volume the engine watches (Patina 1.0 item 657), named by
    // its archetype.
    write(
        &game,
        "data/archetypes/hill.ron",
        &format!(
            "Archetype(id: \"{TALLY}:hill\", persistence: Session,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-ai:trigger-volume\": (size: (6, 6, 6)),
    }})
"
        ),
    );
    // The key the visitor reports by: a tag the game declares (Q11).
    write(
        &game,
        "data/tags/visits.ron",
        &format!("Tag(id: \"{TALLY}:visits\")\n"),
    );
    let base = base_packs(&["base-quests"]);
    Session::open(&game, &base)
        .build()
        .expect("the tally builds against base-quests");
    let players = tmp.path().join(PACK);
    // The body carries base's stream, as base-quests' patch gives base-player's body:
    // what it picks up, kills, crafts, places and breaks goes to its realm.
    player_pack(&players, PACK, &["base:happenings"], true);
    // Its body replaces base-player's designation of the player: it builds on it.
    write(
        &players,
        "mod.toml",
        &std::fs::read_to_string(players.join("mod.toml"))
            .unwrap()
            .replace(
                "data_format = 1\n",
                "data_format = 1\n\n[deps]\nbase-player = \"^0.1\"\n",
            ),
    );
    write(
        &players,
        "data/archetypes/caller.ron",
        &format!(
            "Archetype(id: \"{PACK}:caller\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{TALLY}:caller\": (),
    }})
"
        ),
    );
    write(
        &players,
        "data/archetypes/visitor.ron",
        &format!(
            "Archetype(id: \"{PACK}:visitor\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{TALLY}:visitor\": (),
        \"{TALLY}:visitor--public\": (),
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
        .expect("the tally and base-quests boot");
    let mut server = booted
        // A floor to stand on: base-player's gravity holds, and a body that falls
        // away is out of reach of what it uses.
        .serve_with(
            ServeOptions::default()
                .development()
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
    let at = support::position(&mut server, body);
    let visitor = support::spawn(&mut server, &format!("{PACK}:visitor"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, visitor);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let carrier = support::realm_carrier(&mut server);
    let has_stream = support::part_or_none(&mut server, carrier, "base:happenings").is_some();
    eprintln!("the carrier carries base:happenings: {has_stream}");
    let after_report = ints(&support::part(
        &mut server,
        carrier,
        &format!("{TALLY}:tally--public"),
    ));
    // The probe: the same report through `user.realm.Happenings`.
    let caller = support::spawn(&mut server, &format!("{PACK}:caller"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, caller);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let after_probe = ints(&support::part(
        &mut server,
        carrier,
        &format!("{TALLY}:tally--public"),
    ));
    eprintln!(
        "tally after realm.report (a summed raise): {after_report:?}; after a told kill (a plain raise): {after_probe:?}"
    );
    // A block ada places, then breaks (the engine's E16): her body hears each, and
    // base's stream tells her realm. An edit run as her player, as a use's
    // `world.set_block` is.
    let peer = ada.player_id().expect("accepted");
    let cell = [
        at.x.floor() as i32 + 2,
        at.y.floor() as i32 + 1,
        at.z.floor() as i32,
    ];
    let floor = format!("{PACK}:floor");
    let tally = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            carrier,
            &format!("{TALLY}:tally--public"),
        ))
    };
    for place in [true, false] {
        let floor = floor.clone();
        server
            .with_world(move |world| {
                use manifold_server_state::script_edit as edit;
                let id = world
                    .resource::<std::sync::Arc<manifold_world::BlockRegistry>>()
                    .lookup_by_name(&floor)
                    .expect("the floor block");
                let run =
                    edit::begin_run(world, None, edit::EditActor::Player { peer, lender: None });
                let space = manifold_world::WorldSpaceId::DEFAULT;
                let pos = manifold_world::BlockPos::new(cell[0], cell[1], cell[2]);
                if place {
                    edit::set_block(world, run, space, pos, id).expect("ada places it");
                } else {
                    edit::break_block(world, run, space, pos, edit::Drops::No)
                        .expect("ada breaks it");
                }
                edit::commit_run(world, run);
            })
            .unwrap();
        server.step_with(&mut [&mut ada], 4).unwrap();
    }
    let after_edits = tally(&mut server);
    // A hill placed around ada: the engine's volume sees her come in, her body
    // hears it (`zone_entered`, item 657) and base's stream tells her realm. She
    // joined in the air and falls, so the hill waits for her to land; a volume
    // reaches up from its origin, so it starts half its height below her feet.
    let mut stood = support::position(&mut server, body);
    for _ in 0..400 {
        server.step_with(&mut [&mut ada], 1).unwrap();
        let now = support::position(&mut server, body);
        if now == stood {
            break;
        }
        stood = now;
    }
    support::spawn(
        &mut server,
        &format!("{TALLY}:hill"),
        stood - glam::Vec3::new(0.0, 3.0, 0.0),
    );
    server.step_with(&mut [&mut ada], 8).unwrap();
    let after_zone = tally(&mut server);
    let problems = support::notices(&mut server);
    let visits = ints(&support::part(
        &mut server,
        visitor,
        &format!("{TALLY}:visitor--public"),
    ));
    assert_eq!(
        after_report,
        [2, 1, 0, 0, 0],
        "the realm's tally heard base's stream; visits {visits:?}; after the probe {after_probe:?}; the carrier carries base:happenings: {has_stream}; {problems:#?}"
    );
    assert_eq!(
        after_probe,
        [2, 2, 0, 0, 0],
        "a told kill (a plain raise) is heard too"
    );
    assert_eq!(
        after_edits,
        [2, 4, 1, 1, 0],
        "the block ada placed and broke, heard on her body (E16): {problems:#?}"
    );
    assert_eq!(
        after_zone,
        [2, 5, 1, 1, 1],
        "the hill ada stood in, heard on her body with no search (item 657): {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
