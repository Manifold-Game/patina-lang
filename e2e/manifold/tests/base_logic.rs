//! base-logic's behaviour in Patina (base-lib-2): `Hinge`, `Button` and `Cooldown`,
//! written in the base pack itself (base `scripts/`) and loaded as the pack (its
//! committed component), used by a game's mod through `needs` (K2a), their events
//! heard (K2b) and their `pub var`s read (K2b's getters). The base pack's keys are
//! `base:` (K1), so the engine must key a code module's components in its namespace
//! (E7, in bulk-11).
//!
//! The engine still calls a trait declaration its module's own only when the key's
//! prefix is the module's id (`trait_decls.rs`), and base-logic declares
//! `base::Freezable`, `base::Burnable` and `base::Powered` (K1's trait key, under the
//! owner's L4): it says so as a problem for each and ignores the declaration, comparing
//! offers with uses instead. Those problems are let through here, by their words, until
//! the engine or the trait key changes (batch I's report; asked, with defects-j).
//!
//! - A gate needs a hinge and a cooldown: used, it toggles the hinge if the user's
//!   recharge (`per: .player`, 1 s) has run out, and starts it; its log hears the
//!   hinge's `opened` and reads its `open`. Its knock shares the cooldown under its
//!   own group, for 60 s (base-lib-3: a group per call, parameter defaults): it knocks
//!   once, and the gate's own recharge isn't the knock's.
//! - A bell needs a button: a player's use presses the button, and the bell hears
//!   `pressed(by:)` and reads `presses`.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, repo, write};

const CASTLE: &str = "patina-e2e-castle";
const PACK: &str = "patina-e2e-castle-things";

#[test]
fn a_game_uses_base_logics_hinge_button_and_cooldown() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let castle = tmp.path().join(CASTLE);
    write(
        &castle,
        "mod.toml",
        &format!(
            "[package]
id = \"{CASTLE}\"
name = \"{CASTLE}\"
display_name = \"{CASTLE}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"castle.component.wasm\"
data_format = 1

[deps]
base-logic = \"^0.2\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &castle,
        "scripts/castle.pta",
        "component Gate {
    needs hinge: Hinge
    needs recharge: Cooldown
    sync var uses = 0
    sync var knocks = 0
    on use(user: Player) {
        uses += 1
        if recharge.ready_for(user, group: \"knock\") {
            knocks += 1
            recharge.start_for(user, group: \"knock\", for: 60s)
        }
        if !recharge.ready_for(user) { return }
        recharge.start_for(user)
        hinge.toggle()
    }
}
component GateLog {
    needs hinge: Hinge
    sync var opened = 0
    sync var saw_open = false
    on hinge.opened {
        opened += 1
        saw_open = hinge.open
    }
}
component Bell {
    needs button: Button
    sync var rung = 0
    sync var presses_seen = 0
    on button.pressed(by: Player) {
        rung += 1
        presses_seen = button.presses
    }
}
",
    );
    let base = base_packs(&["base-logic"]);
    let mut session = Session::open(&castle, &base);
    session
        .build()
        .expect("the castle builds against base-logic");

    let content = repo().join("tests/mods/test-patina");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    let archetype = |name: &str, parts: &[&str]| {
        let listed: String = parts
            .iter()
            .map(|p| format!("        \"{p}\": (),\n"))
            .collect();
        write(
            &players,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"manifold-model:model\": (asset: \"test:props/door\"),
{listed}    }})
"
            ),
        );
    };
    archetype(
        "gate",
        &[
            "base:hinge",
            "base:hinge--settings",
            "base:cooldown",
            "base:cooldown--settings",
            "patina-e2e-castle:gate",
            "patina-e2e-castle:gate--public",
            "patina-e2e-castle:gate_log",
            "patina-e2e-castle:gate_log--public",
        ],
    );
    archetype(
        "bell",
        &[
            "base:button",
            "patina-e2e-castle:bell",
            "patina-e2e-castle:bell--public",
        ],
    );
    write(
        &players,
        "mod.toml",
        &std::fs::read_to_string(players.join("mod.toml"))
            .unwrap()
            .replace(
                "data_format = 1\n",
                "data_format = 1\n\n[deps]\ntest-patina = \"^0.1\"\n",
            ),
    );

    let mut test = ModTest::at(&castle);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&content)
        .with_dev_mod(&players)
        .boot()
        .expect("the castle and the base packs boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development().with_model_catalog())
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
    let gate = support::spawn(&mut server, &format!("{PACK}:gate"), at);
    let bell = support::spawn(&mut server, &format!("{PACK}:bell"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let public =
        |server: &mut manifold_mod_test::Server, e: u64, key: &str| support::part(server, e, key);

    // The gate, used: the hinge opens, its event is heard and its `open` read.
    support::use_entity(&mut server, body, gate);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let log = public(&mut server, gate, "patina-e2e-castle:gate_log--public");
    assert_eq!(ints(&log[..1]), [1], "the hinge's `opened` was heard");
    assert_eq!(log[1], 1, "and its `open` read through its getter");
    // At once again: the user's recharge refuses it.
    support::use_entity(&mut server, body, gate);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        ints(&public(&mut server, gate, "patina-e2e-castle:gate--public")),
        [2, 1]
    );
    let log = public(&mut server, gate, "patina-e2e-castle:gate_log--public");
    assert_eq!(ints(&log[..1]), [1], "the cooldown held it");
    // After the recharge (1 s): it closes, which raises no `opened`.
    let rate = support::tick_rate(&mut server);
    server.step_with(&mut [&mut ada], rate + 10).unwrap();
    support::use_entity(&mut server, body, gate);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let log = public(&mut server, gate, "patina-e2e-castle:gate_log--public");
    assert_eq!(ints(&log[..1]), [1]);

    // Three uses: the knock once (its 60 s), the gate's 1 s apart from it.
    assert_eq!(
        ints(&public(&mut server, gate, "patina-e2e-castle:gate--public")),
        [3, 1],
        "used thrice, knocked once"
    );

    // The bell: a use presses the button, which the bell hears with who pressed.
    support::use_entity(&mut server, body, bell);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        ints(&public(&mut server, bell, "patina-e2e-castle:bell--public")),
        [1, 1],
        "rung once, the button's `presses` read"
    );
    // base-logic's traits keyed `base::` are its own since the engine keys a trait
    // under the module's declared namespace (bulk-14): no problem at all.
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// A lever's Cooldown `per: .everyone`: one time for all its users, kept on the lever's
/// own reaction cooldowns since ladder-on-base (so predicted code may ask it too). Ada's
/// pull starts it, so bo's pull at once is refused, as a recharge per player would not
/// be; after it, bo's pull goes.
///
/// A game can't write an enum setting in data yet ("a composite field cannot be
/// written in data yet", the engine's data stage), so this test builds a copy of
/// base-logic whose `per` starts at `.everyone`: its code as base-logic has it.
#[test]
fn a_cooldown_per_everyone_is_one_time_for_all_its_users() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    // base-logic, `per` starting at `.everyone`, built here; the packs it needs as they are.
    let mut base = base_packs(&["base-logic"]);
    let logic = tmp.path().join("base-logic");
    support::copy_tree(
        base.iter().find(|d| d.ends_with("base-logic")).unwrap(),
        &logic,
    );
    let script = logic.join("scripts/cooldown.pta");
    let text = std::fs::read_to_string(&script).unwrap();
    let everyone = text.replace(
        "let per = CooldownPer.player",
        "let per = CooldownPer.everyone",
    );
    assert_ne!(text, everyone);
    std::fs::write(&script, everyone).unwrap();
    let needs: Vec<std::path::PathBuf> = base
        .iter()
        .filter(|d| !d.ends_with("base-logic"))
        .cloned()
        .collect();
    Session::open(&logic, &needs)
        .build()
        .expect("base-logic builds with `per: .everyone`");
    for d in base.iter_mut().filter(|d| d.ends_with("base-logic")) {
        *d = logic.clone();
    }

    let game = tmp.path().join("patina-e2e-levers");
    write(
        &game,
        "mod.toml",
        "[package]
id = \"patina-e2e-levers\"
name = \"patina-e2e-levers\"
display_name = \"patina-e2e-levers\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"levers.component.wasm\"
data_format = 1

[deps]
base-logic = \"^0.2\"

[runtime]
memory = \"scratch\"
",
    );
    write(
        &game,
        "scripts/lever.pta",
        "component Lever {
    needs recharge: Cooldown
    sync var pulls = 0
    on use(user: Player) {
        if !recharge.ready_for(user) { return }
        recharge.start_for(user)
        pulls += 1
    }
}
",
    );
    Session::open(&game, &base)
        .build()
        .expect("the lever builds against base-logic");
    let pack = "patina-e2e-levers-things";
    let players = tmp.path().join(pack);
    player_pack(&players, pack, &[], false);
    write(
        &players,
        "data/archetypes/lever.ron",
        &format!(
            "Archetype(id: \"{pack}:lever\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"base:cooldown\": (),
        \"base:cooldown--settings\": (),
        \"patina-e2e-levers:lever\": (),
        \"patina-e2e-levers:lever--public\": (),
    }})
"
        ),
    );
    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(repo().join("tests/mods/test-patina"))
        .with_dev_mod(&players)
        .boot()
        .expect("the lever and base-logic boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut bo = server.join("bo").expect("bo joins");
    let (mut ada_body, mut bo_body) = (None, None);
    for _ in 0..400 {
        ada_body = ada_body.or_else(|| {
            ada.player_id()
                .and_then(|p| support::body_of(&mut server, p))
        });
        bo_body = bo_body.or_else(|| {
            bo.player_id()
                .and_then(|p| support::body_of(&mut server, p))
        });
        if ada_body.is_some() && bo_body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
    }
    let (ada_body, bo_body) = (ada_body.expect("ada's body"), bo_body.expect("bo's body"));
    let at = support::position(&mut server, ada_body);
    let lever = support::spawn(&mut server, &format!("{pack}:lever"), at);
    server.step_with(&mut [&mut ada, &mut bo], 2).unwrap();
    let pulls = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            lever,
            "patina-e2e-levers:lever--public",
        ))
    };
    support::use_entity(&mut server, ada_body, lever);
    server.step_with(&mut [&mut ada, &mut bo], 4).unwrap();
    assert_eq!(pulls(&mut server), [1], "ada's pull");
    support::use_entity(&mut server, bo_body, lever);
    server.step_with(&mut [&mut ada, &mut bo], 4).unwrap();
    assert_eq!(
        pulls(&mut server),
        [1],
        "bo's at once: one time for everyone"
    );
    let rate = support::tick_rate(&mut server);
    server
        .step_with(&mut [&mut ada, &mut bo], rate + 10)
        .unwrap();
    support::use_entity(&mut server, bo_body, lever);
    server.step_with(&mut [&mut ada, &mut bo], 4).unwrap();
    assert_eq!(pulls(&mut server), [2], "bo's after the recharge");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
