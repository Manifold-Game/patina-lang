//! base-quests' questbook in Patina (base-lib-4), loaded as the pack, used by a game:
//! the game writes a chapter in base's kind of data (`data/quests/<name>.ron`, a
//! `base:chapter` entry the compiler checks against base's `Chapter`, K5; the engine
//! merges it into base's kind, E5) and lists base's `Questbook` and `Happenings` among
//! its realm components.
//!
//! ada joins: her book (`QuestProgress` on her body) opens the quest. A use of the
//! game's caller tells her realm what happened; the questbook counts it, and the quest
//! is done. In the first test the task is base's own `Kill`. In the second the game
//! adds its own kind of task and of reward, which base's code, built before the game
//! existed, calls through the host (E19: the engine hands base a dependent's struct
//! as its key and its fields' bytes); ada then claims the quest's rewards once.

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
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
    Book {
        open,
        counts,
        done,
        eligible,
        claimed,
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
/// is `script`, its caller on a pack of its own; the players' bodies carry base's
/// stream, the book and `parts`.
fn serve(name: &str, chapter: &str, script: &str, parts: &[&str]) -> (Server, tempfile::TempDir) {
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
wasm = \"{name}.component.wasm\"
data_format = 1

[deps]
base-quests = \"^0.3\"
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
    write(&game, &format!("scripts/{name}.pta"), script);
    let base = base_packs(&["base-quests", "base-items", "base-player"]);
    Session::open(&game, &base)
        .build()
        .expect("the game's chapter checks against base's Chapter");
    let players = tmp.path().join(PACK);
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
    let server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    (server, tmp)
}

/// [`serve`], and ada joins; her body is found.
fn boot(name: &str, chapter: &str, script: &str, parts: &[&str]) -> Rig {
    let (mut server, tmp) = serve(name, chapter, script, parts);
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
    Rig {
        server,
        ada,
        body,
        _tmp: tmp,
    }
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

    /// A caller beside ada, which her uses tell her realm through.
    fn caller(&mut self) -> u64 {
        let at = support::position(&mut self.server, self.body);
        let caller = support::spawn(&mut self.server, &format!("{PACK}:caller"), at);
        self.server.step_with(&mut [&mut self.ada], 2).unwrap();
        caller
    }

    /// ada uses `caller`, and four ticks pass.
    fn use_caller(&mut self, caller: u64) {
        support::use_entity(&mut self.server, self.body, caller);
        self.server.step_with(&mut [&mut self.ada], 4).unwrap();
    }

    /// ada asks the realm's questbook for `quest`'s rewards (`on request claim`, its
    /// quest by full id), as the questbook's screen does; five ticks pass.
    fn claim(&mut self, quest: &str) {
        let peer = self.ada.player_id().expect("accepted");
        let carrier = support::realm_carrier(&mut self.server);
        let mut args = Vec::new();
        text(&mut args, quest);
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
         tasks: [(id: \"one\", kind: Kill(creature: \"base:player\", count: 1))]),
    ],
)
"
    );
    let mut r = boot(
        "hunt",
        &chapter,
        "// Tells the user's realm a kill, as a body's hit would.
component Caller {
    on use(user: Player) {
        user.realm.Happenings.tell(user, what: .killed(@base:player))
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
    let caller = r.caller();
    r.use_caller(caller);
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

/// A game's own kind of task (`Hunt`) and of reward (`Medal`) in base's questbook,
/// beside base's own (`Kill`, `CoinReward`) in the same lists: base's code counts the
/// game's task, steps past it to base's, and gives the game's reward when ada claims;
/// a second claim gives nothing.
#[test]
fn a_games_own_task_and_reward_run_in_base_questbook_and_are_claimed_once() {
    let chapter = format!(
        "// A chapter of base's kind, mixing the game's kinds of task and reward with base's.
Chapter(
    id: \"{GAME}:trail\",
    title: \"The Trail\",
    icon: \"base:leather\",
    quests: [
        (id: \"tracks\", title: \"Tracks\", at: (x: 0, y: 0),
         tasks: [
             (id: \"hunt\", kind: Hunt(prey: \"base:player\", times: 2)),
             (id: \"one\", kind: Kill(creature: \"base:player\", count: 1)),
         ],
         rewards: [
             (id: \"medal\", kind: Medal(worth: 3)),
             (id: \"coins\", kind: CoinReward(amount: 5)),
         ]),
    ],
)
"
    );
    let mut r = boot(
        "trail",
        &chapter,
        &format!(
            "{KINDS}\n// Tells a kill to the user's realm, as a body's hit would.
component Caller {{
    on use(user: Player) {{
        user.realm.Happenings.tell(user, what: .killed(@base:player))
    }}
}}
"
        ),
        &[&format!("{GAME}:medals")],
    );
    let quest = format!("{GAME}:trail/tracks");
    let won = format!("{GAME}:medals--public");
    let opened = r.book();
    let caller = r.caller();
    r.use_caller(caller);
    let once = r.book();
    r.use_caller(caller);
    let twice = r.book();
    let before = support::first_int(&mut r.server, r.body, &won);
    r.claim(&quest);
    let claimed = r.whole();
    let after = support::first_int(&mut r.server, r.body, &won);
    r.claim(&quest);
    let again = support::first_int(&mut r.server, r.body, &won);
    let problems = support::notices(&mut r.server);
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
         tasks: [(id: \"one\", kind: Kill(creature: \"base:player\", count: 1))],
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
// Tells a kill to the user's realm and opens base's questbook for them.
component Caller {{
    on use(user: Player) {{
        user.realm.Happenings.tell(user, what: .killed(@base:player))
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
    // ticks the other tests give a use.
    run(&mut server, &mut ada, 4);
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
