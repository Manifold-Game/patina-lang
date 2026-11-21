//! base-quests' questbook in Patina (base-lib-4), loaded as the pack, used by a game:
//! the game writes a chapter in base's kind of data (`data/quests/hunt.ron`, a
//! `base:chapter` entry the compiler checks against base's `Chapter`, K5; the engine
//! merges it into base's kind, E5) and lists base's `Questbook` and `Happenings` among
//! its realm components. Its task is base's own `Kill`.
//!
//! ada joins: her book (`QuestProgress` on her body) opens the quest. A use of the
//! game's caller tells her realm a kill; the questbook counts it, and the quest is done.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, int_at, player_pack, varint, write};

const GAME: &str = "patina-e2e-quests";
const PACK: &str = "patina-e2e-quests-things";

/// A string at `at`: its length, then its bytes.
fn text_at(b: &[u8], at: &mut usize) -> String {
    let n = varint(b, at) as usize;
    let s = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
    *at += n;
    s
}

/// The chapters' revision the book last followed (`seen`, after `unclaimed` in
/// `QuestProgress`'s own part): -1 before its first look.
fn seen(bytes: &[u8]) -> i64 {
    let mut at = 0;
    for _ in 0..varint(bytes, &mut at) {
        text_at(bytes, &mut at);
        int_at(bytes, &mut at);
    }
    int_at(bytes, &mut at)
}

/// The book's open quests, its task counts and its done quests, from
/// `QuestProgress`'s owner part: `open: [string: int]`, `counts: [string: TaskTally]`,
/// `done: [string: Moment]`.
fn book(bytes: &[u8]) -> (Vec<String>, Vec<(String, i64)>, Vec<String>) {
    let mut at = 0;
    let open = (0..varint(bytes, &mut at))
        .map(|_| {
            let id = text_at(bytes, &mut at);
            int_at(bytes, &mut at);
            id
        })
        .collect();
    let counts = (0..varint(bytes, &mut at))
        .map(|_| {
            let id = text_at(bytes, &mut at);
            let count = int_at(bytes, &mut at);
            text_at(bytes, &mut at);
            (id, count)
        })
        .collect();
    let done = (0..varint(bytes, &mut at))
        .map(|_| {
            let id = text_at(bytes, &mut at);
            int_at(bytes, &mut at);
            id
        })
        .collect();
    (open, counts, done)
}

#[test]
fn a_games_chapter_runs_in_base_questbook() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(GAME);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{GAME}\"
name = \"{GAME}\"
display_name = \"{GAME}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"hunt.component.wasm\"
data_format = 1

[deps]
base-quests = \"^0.1\"
base-items = \"^0.1\"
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
            "// On the default realm's carrier: base's stream and base's questbook.
ScopeComponents(id: \"{GAME}:realm\", scope: Realm(\"manifold:default\"),
    components: [\"base:happenings\", \"base:questbook\"])
"
        ),
    );
    write(
        &game,
        "data/quests/hunt.ron",
        &format!(
            "// A chapter of base's kind (`Chapter`), with base's own kind of task.
Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"base:player\", count: 1))]),
    ],
)
"
        ),
    );
    write(
        &game,
        "scripts/hunt.pta",
        "// Tells the user's realm a kill, as a body's hit would.
component Caller {
    on use(user: Player) {
        user.realm.Happenings.tell(user, what: .killed(@base:player))
    }
}
",
    );
    let base = base_packs(&["base-quests", "base-items", "base-player"]);
    Session::open(&game, &base)
        .build()
        .expect("the game's chapter checks against base's Chapter");
    let players = tmp.path().join(PACK);
    // The body carries base's stream and the player's book, as base-quests' patch gives
    // base-player's body.
    player_pack(
        &players,
        PACK,
        &["base:happenings", "base:quest_progress"],
        true,
    );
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
        \"{GAME}:caller\": (),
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
        .expect("the game and base-quests boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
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
    server.step_with(&mut [&mut ada], 4).unwrap();
    let quest = format!("{GAME}:hunt/first");
    let owner = "base:quest_progress--owner";
    let opened = book(&support::part(&mut server, body, owner));
    let seen = seen(&support::part(&mut server, body, "base:quest_progress"));
    let at = support::position(&mut server, body);
    let caller = support::spawn(&mut server, &format!("{PACK}:caller"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, caller);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let after = book(&support::part(&mut server, body, owner));
    let problems = support::notices(&mut server);
    assert_eq!(
        opened,
        (vec![quest.clone()], vec![], vec![]),
        "ada's book opened the game's quest when she arrived (its revision seen: {seen}); \
         after the kill {after:?}; {problems:#?}"
    );
    assert_eq!(
        after,
        (vec![], vec![], vec![quest]),
        "the kill counted, the quest done: {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
