//! base-quests' questbook in Patina (base-lib-4), loaded as the pack, used by a game:
//! the game writes a chapter in base's kind of data (`data/quests/<name>.ron`, a
//! `base:chapter` entry the compiler checks against base's `Chapter`, K5; the engine
//! merges it into base's kind, E5) and lists base's `Questbook` and `Happenings` among
//! its realm components.
//!
//! ada joins: her book (`QuestProgress` on her body) opens the quest. She kills the
//! game's prey: her body hears it and base's stream tells her realm (a game can't tell
//! it a kill itself: `tell` is internal to base-quests); the questbook counts it, and
//! the quest is done. In the first test the task is base's own `Kill`. In the second the game
//! adds its own kind of task and of reward, which base's code, built before the game
//! existed, calls through the host (E19: the engine hands base a dependent's struct
//! as its key and its fields' bytes); ada then claims the quest's rewards once.
//! The last three (Q5, Q7) give base's other kinds of reward at a claim (`Choice`,
//! `LootReward`, `TeamUnlock`), a quest's rewards at once (`auto_claim`), and reopen a
//! done quest for a release (`reopen`, the chapter's `version`), across restarts.
//! The questbook screen's picker claims a `Choice` by the option pressed (base-quests
//! 0.4.3), and a data pack whose chapter names no loot table fails the server's load,
//! at its file and field (Patina question 25: a kind clients load names a server-only
//! registry's entry, checked on the server).

mod prey;
mod support;
// base-quests at run time: a claim without a purse, what the screen lists, quests
// that repeat, and secrets kept off the player's machine (Patina rounds 8 and 9: Q37,
// Q6, R8-5, R8-6).
#[path = "base_questbook/runtime.rs"]
mod runtime;

use std::path::{Path, PathBuf};

use manifold_mod_test::{Client, Identity, ModTest, ServeOptions, Server};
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

/// A `[string: Moment]` map's keys at `at`.
fn moment_keys(bytes: &[u8], at: &mut usize) -> Vec<String> {
    (0..varint(bytes, at))
        .map(|_| {
            let id = text_at(bytes, at);
            int_at(bytes, at);
            id
        })
        .collect()
}

/// The book's open quests, its task counts (sorted by key) and its done quests, from
/// `QuestProgress`'s owner part: `open: [string: int]`, `counts: [string: TaskTally]`,
/// `done: [string: Moment]`.
fn book(bytes: &[u8]) -> (Vec<String>, Vec<(String, i64)>, Vec<String>) {
    let Book {
        open, counts, done, ..
    } = whole_book(bytes);
    (open, counts, done)
}

/// A book read whole: its open quests, its task counts (sorted by key), its done quests,
/// who may claim them (`<quest>/<player id>`) and who has claimed.
#[derive(Debug)]
struct Book {
    open: Vec<String>,
    counts: Vec<(String, i64)>,
    done: Vec<String>,
    eligible: Vec<String>,
    claimed: Vec<String>,
    /// The picker's rows (base-quests 0.4.3): each done quest's `Choice` options, its
    /// full id, the option's place and its label.
    options: Vec<(String, i64, String)>,
    /// What the screen lists of the quests not done (base-quests 0.4.4, Q6): each
    /// one's full id, `open` or `waiting`, and `optional` or "".
    shown: Vec<(String, String, String)>,
    /// Each chapter's key, how many of its quests that count are done, and how many
    /// count (its optional ones not).
    chapters: Vec<(String, i64, i64)>,
    /// A repeating quest's rounds a player hadn't claimed when it reset (base-quests
    /// 0.5.0, Patina R8-5): the quest's full id, the player's id and how many rounds.
    owed: Vec<(String, String, i64)>,
}

/// [`book`], and then who has claimed (`claimed: [string: Moment]`, keyed
/// `<quest>/<player id>`), after `eligible`.
fn whole_book(bytes: &[u8]) -> Book {
    let mut at = 0;
    let open = moment_keys(bytes, &mut at);
    let mut counts: Vec<(String, i64)> = (0..varint(bytes, &mut at))
        .map(|_| {
            let id = text_at(bytes, &mut at);
            let count = int_at(bytes, &mut at);
            text_at(bytes, &mut at);
            (id, count)
        })
        .collect();
    counts.sort();
    let done = moment_keys(bytes, &mut at);
    let eligible = moment_keys(bytes, &mut at);
    let claimed = moment_keys(bytes, &mut at);
    let options = (0..varint(bytes, &mut at))
        .map(|_| {
            let quest = text_at(bytes, &mut at);
            let choice = int_at(bytes, &mut at);
            (quest, choice, text_at(bytes, &mut at))
        })
        .collect();
    let shown = (0..varint(bytes, &mut at))
        .map(|_| {
            let quest = text_at(bytes, &mut at);
            let state = text_at(bytes, &mut at);
            (quest, state, text_at(bytes, &mut at))
        })
        .collect();
    let chapters = (0..varint(bytes, &mut at))
        .map(|_| {
            let chapter = text_at(bytes, &mut at);
            let done = int_at(bytes, &mut at);
            (chapter, done, int_at(bytes, &mut at))
        })
        .collect();
    let owed = (0..varint(bytes, &mut at))
        .map(|_| {
            let quest = text_at(bytes, &mut at);
            let player = text_at(bytes, &mut at);
            (quest, player, int_at(bytes, &mut at))
        })
        .collect();
    Book {
        open,
        counts,
        done,
        eligible,
        claimed,
        options,
        shown,
        chapters,
        owed,
    }
}

/// A game on base's questbook, booted with ada in it.
struct Rig {
    server: Server,
    ada: Client,
    body: u64,
    // Kept for the run: the mods live in it.
    _tmp: tempfile::TempDir,
}

/// Serve a game whose chapter is `chapter` (`data/quests/<name>.ron`) and whose script
/// is `script`, its caller (when the script has one) on a pack of its own; the game
/// has a prey to kill, and the players' bodies carry base's stream, the book and
/// `parts`.
fn serve(name: &str, chapter: &str, script: &str, parts: &[&str]) -> (Server, tempfile::TempDir) {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let mods = write_game(tmp.path(), name, chapter, script, parts);
    let server = boot_mods(&mods, None);
    (server, tmp)
}

/// The folders a game on base's questbook is served from: the game, base's packs and
/// the players' pack.
struct Mods {
    game: PathBuf,
    base: Vec<PathBuf>,
    players: PathBuf,
}

/// [`serve`]'s mods, written in `tmp` and the game built; and its chest, a loot table
/// of three leathers (`<game>:chest`).
fn write_game(tmp: &Path, name: &str, chapter: &str, script: &str, parts: &[&str]) -> Mods {
    let game = tmp.join(GAME);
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
wasm = \"{name}.component.wasm\"
data_format = 1

[deps]
base-quests = \"^0.5\"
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
    write(&game, &format!("data/quests/{name}.ron"), chapter);
    write(
        &game,
        "data/loot_tables/chest.ron",
        &format!(
            "// What a quest's `LootReward` rolls: three leathers.
LootTable(
    id: \"{GAME}:chest\",
    pools: [
        Pool(rolls: Const(1), entries: [
            Item(item: \"base:leather\", functions: [SetCount(Const(3))]),
        ]),
    ],
)
"
        ),
    );
    prey::declare(&game, GAME);
    write(&game, &format!("scripts/{name}.pta"), script);
    let base = base_packs(&["base-quests", "base-items", "base-player"]);
    Session::open(&game, &base)
        .build()
        .expect("the game's chapter checks against base's Chapter");
    let players = tmp.join(PACK);
    // The body carries base's stream and the player's book, as base-quests' patch gives
    // base-player's body.
    let mut all = vec!["base:happenings", "base:quest_progress"];
    all.extend_from_slice(parts);
    player_pack(&players, PACK, &all, true);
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
    if script.contains("component Caller") {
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
    }
    Mods {
        game,
        base,
        players,
    }
}

/// The game served, its saves in `saves` when there are any.
fn boot_mods(mods: &Mods, saves: Option<&Path>) -> Server {
    let mut test = ModTest::at(&mods.game);
    for dir in &mods.base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&mods.players)
        .boot()
        .expect("the game and base-quests boot");
    let mut options = ServeOptions::default()
        .development()
        .fill_block(format!("{PACK}:floor"));
    if let Some(saves) = saves {
        options = options.saves_in(saves);
    }
    booted.serve_with(options).expect("a development session")
}

/// [`serve`], and ada joins; her body is found.
fn boot(name: &str, chapter: &str, script: &str, parts: &[&str]) -> Rig {
    let (mut server, tmp) = serve(name, chapter, script, parts);
    let ada = server.join("ada").expect("ada joins");
    let (ada, body) = body_found(&mut server, ada);
    Rig {
        server,
        ada,
        body,
        _tmp: tmp,
    }
}

/// `ada` once her body is found, and it, four ticks on.
fn body_found(server: &mut Server, mut ada: Client) -> (Client, u64) {
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut *server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step_with(&mut [&mut ada], 4).unwrap();
    (ada, body)
}

impl Rig {
    /// The book on ada's body: its open quests, its counts as `<task>=<n>` and its done
    /// quests.
    fn book(&mut self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let Book {
            open, counts, done, ..
        } = self.whole();
        let counts = counts
            .into_iter()
            .map(|(k, n)| format!("{k}={n}"))
            .collect();
        (open, counts, done)
    }

    /// The book on ada's body, read whole.
    fn whole(&mut self) -> Book {
        whole_book(&support::part(
            &mut self.server,
            self.body,
            "base:quest_progress--owner",
        ))
    }

    /// ada kills a prey beside her, and ten ticks pass: the death lands in a tick or
    /// two, her body hears it and base's stream tells her realm.
    fn kill_prey(&mut self) {
        prey::kill(&mut self.server, &self.ada, self.body, GAME);
        self.server.step_with(&mut [&mut self.ada], 10).unwrap();
    }

    /// ada asks the realm's questbook for `quest`'s rewards (`on request claim`, its
    /// quest by full id), as the questbook's screen does; five ticks pass.
    fn claim(&mut self, quest: &str) {
        self.claim_choosing(quest, None);
    }

    /// [`Self::claim`], with a `Choice` reward's option when there is one: the request's
    /// `choice: int?`.
    fn claim_choosing(&mut self, quest: &str, choice: Option<i64>) {
        let peer = self.ada.player_id().expect("accepted");
        let carrier = support::realm_carrier(&mut self.server);
        let mut args = Vec::new();
        text(&mut args, quest);
        if let Some(n) = choice {
            args.push(1);
            let mut z = ((n << 1) ^ (n >> 63)) as u64;
            loop {
                let b = (z & 0x7f) as u8;
                z >>= 7;
                if z == 0 {
                    args.push(b);
                    break;
                }
                args.push(b | 0x80);
            }
        }
        let submitted = self
            .server
            .with_world(move |world| {
                let uuid = world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.player_id == peer)
                    .map(|e| e.persistent_uuid.0)
                    .expect("connected");
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    manifold_ecs::Entity::from_bits(carrier).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world,
                    peer,
                    uuid,
                    subject,
                    "base:questbook",
                    "claim",
                    args,
                    false,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
        assert_eq!(submitted, Ok(()), "the claim is taken");
        self.server.step_with(&mut [&mut self.ada], 5).unwrap();
    }
}

/// `s` as a request argument: its length, then its bytes.
fn text(out: &mut Vec<u8>, s: &str) {
    let mut n = s.len() as u64;
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
    out.extend_from_slice(s.as_bytes());
}

#[test]
fn a_games_chapter_runs_in_base_questbook() {
    let chapter = format!(
        "// A chapter of base's kind (`Chapter`), with base's own kind of task.
Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))]),
    ],
)
"
    );
    let mut r = boot(
        "hunt",
        &chapter,
        "// The game's code, which this test doesn't run: its chapter is data.
pub component Keepsake {
    sync var held = 0

    pub fn hold() {
        held += 1
    }
}
",
        &[],
    );
    let quest = format!("{GAME}:hunt/first");
    let opened = book(&support::part(
        &mut r.server,
        r.body,
        "base:quest_progress--owner",
    ));
    let seen = seen(&support::part(&mut r.server, r.body, "base:quest_progress"));
    r.kill_prey();
    let after = book(&support::part(
        &mut r.server,
        r.body,
        "base:quest_progress--owner",
    ));
    let problems = support::notices(&mut r.server);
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
    r.server.shutdown().unwrap();
}

/// The game's own kinds of task and reward (Patina source), and its medals.
const KINDS: &str = "// The game's own kinds of task and reward, offering base's traits: base's
// questbook calls them through the host (E19).
pub struct Hunt: QuestTask {
    prey: Archetype
    times: int = 1

    fn goal() -> int => times
    fn counts(what: Happened) -> int => match what {
        .killed(victim) where victim == prey => 1
        else => 0
    }
}

pub struct Medal: QuestReward {
    worth: int = 1

    fn give(to: Player, choice: int?) acts {
        if let p: Player with Medals = to {
            p.Medals.award(worth)
        }
    }
}

// What the game's medals are worth to a player, on their body.
pub component Medals {
    sync var won = 0

    pub fn award(worth: int) {
        won += worth
    }
}
";

/// The game's chapter mixing its own kinds of task and reward with base's: a medal and
/// five of base's coins for two hunts and a kill.
fn trail_chapter() -> String {
    format!(
        "// A chapter of base's kind, mixing the game's kinds of task and reward with base's.
Chapter(
    id: \"{GAME}:trail\",
    title: \"The Trail\",
    icon: \"base:leather\",
    quests: [
        (id: \"tracks\", title: \"Tracks\", at: (x: 0, y: 0),
         tasks: [
             (id: \"hunt\", kind: Hunt(prey: \"{GAME}:prey\", times: 2)),
             (id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1)),
         ],
         rewards: [
             (id: \"medal\", kind: Medal(worth: 3)),
             (id: \"coins\", kind: CoinReward(amount: 5)),
         ]),
    ],
)
"
    )
}

/// ada's coins: the balance in her purse's owner part.
fn coins(r: &mut Rig) -> u64 {
    support::varint(
        &support::part(&mut r.server, r.body, "base:coin_purse--owner"),
        &mut 0,
    )
}

/// A game's own kind of task (`Hunt`) and of reward (`Medal`) in base's questbook,
/// beside base's own (`Kill`, `CoinReward`) in the same lists: base's code counts the
/// game's task, steps past it to base's, and gives the game's reward and base's coins
/// (into the purse ada carries) when she claims; a second claim gives nothing.
#[test]
fn a_games_own_task_and_reward_run_in_base_questbook_and_are_claimed_once() {
    let chapter = trail_chapter();
    let medals = format!("{GAME}:medals");
    let mut r = boot(
        "trail",
        &chapter,
        KINDS,
        &[&medals, "base:coin_purse", "base:coin_purse--owner"],
    );
    let quest = format!("{GAME}:trail/tracks");
    let won = format!("{GAME}:medals--public");
    let opened = r.book();
    r.kill_prey();
    let once = r.book();
    r.kill_prey();
    let twice = r.book();
    let before = support::first_int(&mut r.server, r.body, &won);
    assert_eq!(coins(&mut r), 0, "no coins before the claim");
    r.claim(&quest);
    let claimed = r.whole();
    let after = support::first_int(&mut r.server, r.body, &won);
    let earned = coins(&mut r);
    r.claim(&quest);
    let again = support::first_int(&mut r.server, r.body, &won);
    let problems = support::notices(&mut r.server);
    assert_eq!(earned, 5, "base's coins, earned into ada's purse");
    assert_eq!(coins(&mut r), 5, "and not again");
    assert_eq!(
        opened.0,
        vec![quest.clone()],
        "the quest opened when ada arrived: {opened:?}; {problems:#?}"
    );
    assert_eq!(
        once,
        (
            vec![quest.clone()],
            vec![format!("{quest}/hunt=1"), format!("{quest}/one=1")],
            vec![]
        ),
        "one hunt of two (the game's task, counted by base's code) and the kill (base's, \
         after it in the list; the counts are sorted by key): {problems:#?}"
    );
    assert_eq!(
        twice,
        (vec![], vec![], vec![quest.clone()]),
        "the second kill completes the quest: {problems:#?}"
    );
    assert_eq!(before, 0, "no medal before the claim");
    assert_eq!(
        claimed.claimed.len(),
        1,
        "the book records ada's claim: {claimed:?}; {problems:#?}"
    );
    assert_eq!(
        claimed.claimed, claimed.eligible,
        "the claim is the one ada was eligible for"
    );
    assert_eq!(
        after, 3,
        "the claim gives the game's reward, its field read from the chapter: {claimed:?}; \
         {problems:#?}"
    );
    assert_eq!(again, 3, "a second claim gives nothing");
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// K8: base's questbook screen (`assets/ui/screens/questbook.ui.ron` in base-quests,
/// keyed `base:questbook`), opened by the game's code, reaches ada's machine; its
/// Claim button's request goes to the realm's carrier (the screen is about the realm),
/// where base's questbook gives the game's reward.
#[test]
fn the_questbook_screen_opens_and_its_claim_gives_the_reward() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"medal\", kind: Medal(worth: 2))]),
    ],
)
"
    );
    let (mut server, _tmp) = serve(
        "hunt",
        &chapter,
        &format!(
            "{KINDS}
// Opens base's questbook for the user.
component Caller {{
    on use(user: Player) {{
        user.open_screen(@base:questbook)
    }}
}}
"
        ),
        &[&format!("{GAME}:medals")],
    );
    const DT: f32 = 1.0 / 60.0;
    let mut ada = server
        .join_viewer(
            "ada",
            manifold_mod_test::ViewerOptions { player_model: None },
        )
        .expect("ada joins");
    // `n` ticks, each with a frame on ada's machine after it.
    fn run(server: &mut Server, ada: &mut manifold_mod_test::Viewer, n: u32) {
        for _ in 0..n {
            server
                .step_with_viewers(&mut [], &mut [&mut *ada], 1)
                .unwrap();
            ada.frame(DT);
        }
    }
    run(&mut server, &mut ada, 60);
    let peer = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, peer).expect("ada's body");
    let quest = format!("{GAME}:hunt/first");
    let won = format!("{GAME}:medals--public");
    let at = support::position(&mut server, body);
    let caller = support::spawn(&mut server, &format!("{PACK}:caller"), at);
    run(&mut server, &mut ada, 2);
    // ada kills a prey, then opens the book.
    prey::kill(&mut server, ada.client(), body, GAME);
    support::use_entity(&mut server, body, caller);
    let mut screen = None;
    for _ in 0..60 {
        run(&mut server, &mut ada, 1);
        screen = questbook(&ada);
        if screen.is_some() {
            break;
        }
    }
    let problems = support::notices(&mut server);
    let screen = screen.unwrap_or_else(|| panic!("the questbook opened for ada: {problems:#?}"));
    // The screen can reach ada before the realm has heard the kill: give the book the
    // ticks the other tests give a kill.
    run(&mut server, &mut ada, 10);
    let book = whole_book(&support::part(
        &mut server,
        body,
        "base:quest_progress--owner",
    ));
    let problems = support::notices(&mut server);
    assert_eq!(
        book.done,
        vec![quest.clone()],
        "the kill completed the quest (open {:?}, counts {:?}): {problems:#?}",
        book.open,
        book.counts
    );
    let before = support::first_int(&mut server, body, &won);
    // Claim, as the screen's button sends it: the quest's id, read from its row.
    manifold_client_state::screens::send_request(
        ada.world(),
        &screen,
        manifold_ui_runtime::ScreenRequest {
            component: "base:questbook".into(),
            request: "claim".into(),
            subject: None,
            args: vec![manifold_ui_protocol::BindingValue::Str(
                quest.as_str().into(),
            )],
        },
    );
    run(&mut server, &mut ada, 10);
    let after = support::first_int(&mut server, body, &won);
    let claimed = whole_book(&support::part(
        &mut server,
        body,
        "base:quest_progress--owner",
    ));
    let problems = support::notices(&mut server);
    assert_eq!(before, 0, "no medal before the claim");
    assert_eq!(
        after, 2,
        "the screen's claim reached the realm's questbook, which gave the reward: \
         {claimed:?}; {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// Base's questbook screen as ada's machine has it open, opened by the server.
fn questbook(
    viewer: &manifold_mod_test::Viewer,
) -> Option<manifold_client_state::screens::OpenClientScreen> {
    let world = viewer.world();
    if !world.contains_resource::<manifold_client_state::screens::ClientScreens>() {
        return None;
    }
    world
        .resource::<manifold_client_state::screens::ClientScreens>()
        .open()
        .into_iter()
        .find(|s| s.key == "base:questbook" && s.id.is_some())
}

/// The items minted so far, each kind and count and the source the ledger names.
fn minted(server: &mut Server) -> Vec<(String, u64, String)> {
    server
        .with_world(|world| {
            let ledger = world.resource::<manifold_server_state::items::ItemLedger>();
            ledger
                .entries()
                .filter_map(|e| match &e.body {
                    manifold_item::ledger::LedgerBody::Mint { item, source, .. } => {
                        Some((item.kind.to_string(), item.count, format!("{source:?}")))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap()
}

/// The names a holder's `Unlocks` holds (base's team reward), none when it has none.
fn unlocked(server: &mut Server, entity: u64) -> Vec<String> {
    match support::part_or_none(server, entity, "base:unlocks--owner") {
        None => Vec::new(),
        Some(b) => {
            let mut at = 0;
            (0..varint(&b, &mut at))
                .map(|_| text_at(&b, &mut at))
                .collect()
        }
    }
}

/// Q5: base's other kinds of reward, given at ada's claim. `Choice` gives the option
/// the claim picks (the game's medals, worth 2 or 5): a claim without a choice gives
/// nothing and marks nothing. `LootReward` rolls the game's chest for her (three
/// leathers, minted as loot), and `TeamUnlock` gives its name to the quest's
/// holder, ada alone: her own body's `Unlocks`. A second claim gives nothing.
#[test]
fn a_choice_a_loot_roll_and_a_team_reward_are_given_at_a_claim() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [
             (id: \"pick\", kind: Choice(of: [Medal(worth: 2), Medal(worth: 5)])),
             (id: \"roll\", kind: LootReward(table: \"{GAME}:chest\")),
             (id: \"gate\", kind: TeamUnlock(name: \"orchard_gate\")),
         ]),
    ],
)
"
    );
    let mut r = boot("hunt", &chapter, KINDS, &[&format!("{GAME}:medals")]);
    let quest = format!("{GAME}:hunt/first");
    let won = format!("{GAME}:medals--public");
    r.kill_prey();
    assert_eq!(r.whole().done, vec![quest.clone()], "the kill completed it");
    let leathers = |r: &mut Rig| -> u64 {
        minted(&mut r.server)
            .into_iter()
            .filter(|(kind, _, source)| kind == "base:leather" && source.contains("Loot"))
            .map(|(_, n, _)| n)
            .sum()
    };

    r.claim(&quest);
    r.claim_choosing(&quest, Some(7));
    let refused = r.whole();
    assert!(refused.claimed.is_empty(), "nothing marked: {refused:?}");
    assert_eq!(support::first_int(&mut r.server, r.body, &won), 0);
    assert_eq!(leathers(&mut r), 0, "no roll");

    r.claim_choosing(&quest, Some(1));
    let problems = support::notices(&mut r.server);
    assert_eq!(
        support::first_int(&mut r.server, r.body, &won),
        5,
        "the second option: {problems:#?}"
    );
    assert_eq!(
        leathers(&mut r),
        3,
        "the chest's roll: {:?}",
        minted(&mut r.server)
    );
    assert_eq!(unlocked(&mut r.server, r.body), ["orchard_gate"]);
    assert_eq!(r.whole().claimed.len(), 1);

    r.claim_choosing(&quest, Some(0));
    assert_eq!(support::first_int(&mut r.server, r.body, &won), 5, "once");
    assert_eq!(leathers(&mut r), 3);
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// Q5: `auto_claim: true` gives the quest's rewards when it completes, to ada, online
/// and eligible, as her claim would, and marks it claimed: no claim is needed, and
/// one after gives nothing.
#[test]
fn an_auto_claim_quest_gives_its_rewards_when_it_completes() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"daily\", title: \"Daily Hunt\", at: (x: 0, y: 0), auto_claim: true,
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"medal\", kind: Medal(worth: 4))]),
    ],
)
"
    );
    let mut r = boot("hunt", &chapter, KINDS, &[&format!("{GAME}:medals")]);
    let quest = format!("{GAME}:hunt/daily");
    let won = format!("{GAME}:medals--public");
    r.kill_prey();
    let book = r.whole();
    let problems = support::notices(&mut r.server);
    assert_eq!(book.done, vec![quest.clone()], "{problems:#?}");
    assert_eq!(
        support::first_int(&mut r.server, r.body, &won),
        4,
        "given at once: {book:?}; {problems:#?}"
    );
    assert_eq!(book.claimed, book.eligible, "and marked claimed");
    r.claim(&quest);
    assert_eq!(support::first_int(&mut r.server, r.body, &won), 4);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// Q7: a release reopens a quest. ada completes "First Blood" and claims its medal;
/// the game's next release adds a task and marks the quest `reopen: 1` at the
/// chapter's `version: 1`. When she comes back her book opens it again (done no
/// more, her claim kept), the added task to do; done again, her claim gives nothing
/// twice. A third start, at the same version, leaves it done.
#[test]
fn a_release_reopens_a_quest_once_and_its_claim_stays() {
    let chapter = |version: u32, reopen: &str, tasks: &str| {
        format!(
            "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    version: {version},
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0){reopen},
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1)){tasks}],
         rewards: [(id: \"medal\", kind: Medal(worth: 2))]),
    ],
)
"
        )
    };
    home();
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    let ada_id = Identity::seeded(205);
    let parts = [format!("{GAME}:medals")];
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let mods = write_game(tmp.path(), "hunt", &chapter(0, "", ""), KINDS, &parts);
    let quest = format!("{GAME}:hunt/first");
    let won = format!("{GAME}:medals--public");
    let start = |mods: &Mods| -> Rig {
        let mut server = boot_mods(mods, Some(&saves));
        let ada = server.join_as("ada", &ada_id).expect("ada joins");
        let (ada, body) = body_found(&mut server, ada);
        Rig {
            server,
            ada,
            body,
            _tmp: tempfile::tempdir().unwrap(),
        }
    };

    let mut r = start(&mods);
    r.kill_prey();
    r.claim(&quest);
    let first = r.whole();
    assert_eq!(first.done, vec![quest.clone()]);
    assert_eq!(first.claimed.len(), 1);
    assert_eq!(support::first_int(&mut r.server, r.body, &won), 2);
    drop(r.ada);
    r.server.shutdown().unwrap();

    // Release 1: an added task, the quest reopened for it.
    let release = chapter(
        1,
        ", reopen: 1",
        &format!(", (id: \"two\", kind: Kill(creature: \"{GAME}:prey\", count: 2))"),
    );
    write(&mods.game, "data/quests/hunt.ron", &release);
    Session::open(&mods.game, &mods.base)
        .build()
        .expect("the release's chapter checks");
    let mut r = start(&mods);
    let reopened = r.whole();
    let problems = support::notices(&mut r.server);
    assert_eq!(
        reopened.open,
        vec![quest.clone()],
        "open again: {problems:#?}"
    );
    assert!(reopened.done.is_empty(), "{reopened:?}");
    assert_eq!(reopened.claimed, first.claimed, "her claim kept");
    r.kill_prey();
    r.kill_prey();
    assert_eq!(r.whole().done, vec![quest.clone()], "done again");
    r.claim(&quest);
    assert_eq!(
        support::first_int(&mut r.server, r.body, &won),
        2,
        "her claim gives nothing twice"
    );
    drop(r.ada);
    r.server.shutdown().unwrap();

    // The same release again: once per book.
    let mut r = start(&mods);
    assert_eq!(r.whole().done, vec![quest.clone()], "still done");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    drop(r.ada);
    r.server.shutdown().unwrap();
}

/// The questbook screen's picker (base-quests 0.4.3): a done quest whose rewards hold a
/// `Choice` lists its options in the book (`options`), and the screen shows a button for
/// each. Pressing "2. Medal" claims the quest with that option (`choice: 1`): the medal
/// worth 5, and the options go, ada having claimed. The quest's plain Claim, without a
/// choice, was refused first.
#[test]
fn the_questbook_screens_picker_claims_the_option_pressed() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"pick\", kind: Choice(of: [Medal(worth: 2), Medal(worth: 5)]))]),
    ],
)
"
    );
    let (mut server, _tmp) = serve(
        "hunt",
        &chapter,
        &format!(
            "{KINDS}
// Opens base's questbook for the user.
component Caller {{
    on use(user: Player) {{
        user.open_screen(@base:questbook)
    }}
}}
"
        ),
        &[&format!("{GAME}:medals")],
    );
    const DT: f32 = 1.0 / 60.0;
    let mut ada = server
        .join_viewer(
            "ada",
            manifold_mod_test::ViewerOptions { player_model: None },
        )
        .expect("ada joins");
    fn run(server: &mut Server, ada: &mut manifold_mod_test::Viewer, n: u32) {
        for _ in 0..n {
            server
                .step_with_viewers(&mut [], &mut [&mut *ada], 1)
                .unwrap();
            ada.frame(DT);
        }
    }
    run(&mut server, &mut ada, 60);
    let peer = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, peer).expect("ada's body");
    let quest = format!("{GAME}:hunt/first");
    let won = format!("{GAME}:medals--public");
    let at = support::position(&mut server, body);
    let caller = support::spawn(&mut server, &format!("{PACK}:caller"), at);
    run(&mut server, &mut ada, 2);
    prey::kill(&mut server, ada.client(), body, GAME);
    support::use_entity(&mut server, body, caller);
    let mut screen = None;
    for _ in 0..60 {
        run(&mut server, &mut ada, 1);
        screen = questbook(&ada);
        if screen.is_some() {
            break;
        }
    }
    let problems = support::notices(&mut server);
    assert!(
        screen.is_some(),
        "the questbook opened for ada: {problems:#?}"
    );
    run(&mut server, &mut ada, 10);
    let book = whole_book(&support::part(
        &mut server,
        body,
        "base:quest_progress--owner",
    ));
    let problems = support::notices(&mut server);
    assert_eq!(book.done, vec![quest.clone()], "{problems:#?}");
    assert_eq!(
        book.options,
        [
            (quest.clone(), 0, "1. Medal".to_string()),
            (quest.clone(), 1, "2. Medal".to_string()),
        ],
        "the picker's rows: {book:?}"
    );
    let shown = manifold_client_state::screens::shown_parts(ada.world());
    let buttons: Vec<String> = shown
        .iter()
        .filter(|(key, _)| key == "base:questbook")
        .flat_map(|(_, parts)| parts.iter())
        .filter_map(|p| match p {
            manifold_client_state::screens::ScreenPart::Button { label, .. } => {
                Some(label.to_string())
            }
            _ => None,
        })
        .collect();
    assert!(
        buttons.iter().any(|b| b == "1. Medal") && buttons.iter().any(|b| b == "2. Medal"),
        "a button for each option: {buttons:?}"
    );

    // The plain Claim sends no choice: refused, nothing marked.
    assert!(manifold_client_state::screens::press(
        ada.world(),
        "base:questbook",
        "Claim"
    ));
    run(&mut server, &mut ada, 10);
    assert_eq!(support::first_int(&mut server, body, &won), 0, "refused");

    assert!(
        manifold_client_state::screens::press(ada.world(), "base:questbook", "2. Medal"),
        "the second option's button shows and is enabled"
    );
    run(&mut server, &mut ada, 10);
    let after = whole_book(&support::part(
        &mut server,
        body,
        "base:quest_progress--owner",
    ));
    let problems = support::notices(&mut server);
    assert_eq!(
        support::first_int(&mut server, body, &won),
        5,
        "the option pressed: {after:?}; {problems:#?}"
    );
    assert_eq!(after.claimed.len(), 1, "{after:?}");
    assert!(
        after.options.is_empty(),
        "claimed, its options go: {after:?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// Patina question 25 (the owner's decision of 2026-12-05): a chapter reaches clients,
/// and its loot reward names a loot table, which only servers load. The server checks
/// the table's key at load: a data pack whose chapter names no table (`<game>:nope`,
/// which no build checked) fails the server's load, in words naming the pack's file
/// and the field.
#[test]
fn a_data_packs_chapter_naming_no_loot_table_fails_the_servers_load() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"roll\", kind: LootReward(table: \"{GAME}:chest\"))]),
    ],
)
"
    );
    let parts = [format!("{GAME}:medals")];
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let mods = write_game(tmp.path(), "hunt", &chapter, KINDS, &parts);
    const EXTRA: &str = "patina-e2e-quests-extra";
    let pack = |table: &str| -> PathBuf {
        let dir = tmp.path().join(EXTRA);
        write(
            &dir,
            "mod.toml",
            &format!(
                "[package]
id = \"{EXTRA}\"
name = \"{EXTRA}\"
display_name = \"{EXTRA}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1

[deps]
base-quests = \"^0.5\"
{GAME} = \"^0.1\"
"
            ),
        );
        write(
            &dir,
            "data/quests/extra.ron",
            &format!(
                "Chapter(
    id: \"{EXTRA}:extra\",
    title: \"Extra\",
    icon: \"base:leather\",
    quests: [
        (id: \"more\", title: \"More\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"roll\", kind: LootReward(table: \"{table}\"))]),
    ],
)
"
            ),
        );
        dir
    };
    let outcome = |extra: &Path| -> Result<(), String> {
        let mut test = ModTest::at(&mods.game);
        for dir in &mods.base {
            test = test.with_dev_mod(dir);
        }
        let booted = test
            .with_dev_mod(&mods.players)
            .with_dev_mod(extra)
            .boot()
            .map_err(|e| format!("boot: {e}"))?;
        let server = booted
            .serve_with(
                ServeOptions::default()
                    .development()
                    .fill_block(format!("{PACK}:floor")),
            )
            .map_err(|e| format!("serve: {e}"))?;
        server.shutdown().unwrap();
        Ok(())
    };

    // A table the game has: the pack loads.
    let good = pack(&format!("{GAME}:chest"));
    assert_eq!(outcome(&good), Ok(()), "a table the game has loads");

    let bad = pack(&format!("{GAME}:nope"));
    let said = outcome(&bad).expect_err("a table no one has fails the server's load");
    for words in [
        format!("\"{GAME}:nope\" is not a manifold:loot-table entry"),
        "quests/extra.ron".to_string(),
        EXTRA.to_string(),
        "rewards[0].kind.table".to_string(),
    ] {
        assert!(said.contains(&words), "{words:?} in {said}");
    }
}
