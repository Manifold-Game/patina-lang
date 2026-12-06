//! base-quests at run time (Patina rounds 8 and 9). Q37: every player carries a purse
//! because base-quests' patch to the player archetype says so, and a game whose player
//! has none (this game's own player archetype, without `base:coin_purse`) fails the
//! claim at the reward's line, in the engine's words, and gives nothing. Q6: what the
//! questbook screen lists (`shown`, by each quest's `visible`) and each chapter's count
//! (its optional quests not counted); a quest that repeats (`repeat: Every(...)`)
//! resets on the engine's clock with nothing happening, and its round's unclaimed
//! rewards stay the player's to claim (R8-5, base-quests 0.5.0); a period that is no
//! time is the game's build error (R8-5); a secret's id never reaches the player's
//! machine before it is done (R8-6). Q39: a game's chapter whose `requires_any` makes a
//! circle with a way out builds, and its quests open through the way out.

use super::*;

/// A chapter of `quests` (each a quest's RON, its tasks one kill of the prey).
fn chapter_of(quests: &[&str]) -> String {
    let quests: Vec<String> = quests
        .iter()
        .map(|q| {
            format!(
                "        ({q},
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))]),
"
            )
        })
        .collect();
    format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
{}    ],
)
",
        quests.concat()
    )
}

/// A quest's full id in the game's chapter.
fn full(id: &str) -> String {
    format!("{GAME}:hunt/{id}")
}

/// Q37: the game's player carries no purse (its archetype names none, and replaces
/// base-player's, which base-quests' patch gives one). Base's `CoinReward` asks the
/// purse for the coins with no check: the claim's run fails at that line in
/// rewards.pta, in the engine's words, and gives nothing: the game's medal after it is
/// not given and the claim is not marked.
#[test]
fn a_coin_reward_for_a_player_without_a_purse_fails_the_claim() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"first\", title: \"First Blood\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [
             (id: \"coins\", kind: CoinReward(amount: 5)),
             (id: \"medal\", kind: Medal(worth: 3)),
         ]),
    ],
)
"
    );
    let mut r = boot("hunt", &chapter, KINDS, &[&format!("{GAME}:medals")]);
    let quest = full("first");
    let won = format!("{GAME}:medals--public");
    assert!(
        support::part_or_none(&mut r.server, r.body, "base:coin_purse--owner").is_none(),
        "the game's player carries no purse"
    );
    r.kill_prey();
    assert_eq!(r.whole().done, vec![quest.clone()], "the kill completed it");
    r.claim(&quest);
    let book = r.whole();
    let notices = support::notices(&mut r.server);
    assert_eq!(
        support::first_int(&mut r.server, r.body, &won),
        0,
        "nothing given: {notices:#?}"
    );
    assert!(book.claimed.is_empty(), "the claim not marked: {book:?}");
    assert_eq!(notices.len(), 1, "one failed run: {notices:#?}");
    assert!(
        notices[0].contains("doesn't carry that mod's component")
            && notices[0].contains("rewards.pta"),
        "the claim failed at the reward's line, in the engine's words: {notices:#?}"
    );
    r.server.shutdown().unwrap();
}

/// Q6: the book lists what the questbook screen shows of the quests not done. `a`
/// is open; `b` (`visible: always`, the default) waits on `a` and is listed waiting;
/// `c` (`when_open`) waits on `a` and is not listed until it opens; `d` (`when_done`, a
/// secret) is open and not listed; `e` is open and `optional`. The chapter counts four
/// quests, `e` not among them: a kill does `a`, `d` and `e` (two of four), and a
/// second `b` and `c`: the chapter is done, four of four.
#[test]
fn the_book_lists_quests_by_visible_and_counts_a_chapter_without_its_optional_ones() {
    let chapter = chapter_of(&[
        "id: \"a\", title: \"A\", at: (x: 0, y: 0)",
        "id: \"b\", title: \"B\", at: (x: 1, y: 0), requires: [\"a\"]",
        "id: \"c\", title: \"C\", at: (x: 2, y: 0), requires: [\"a\"], visible: when_open",
        "id: \"d\", title: \"D\", at: (x: 3, y: 0), visible: when_done",
        "id: \"e\", title: \"E\", at: (x: 4, y: 0), optional: true",
    ]);
    let mut r = boot("hunt", &chapter, KINDS, &[]);
    let row = |id: &str, state: &str, note: &str| (full(id), state.to_string(), note.to_string());
    let counts = |b: &Book| -> Vec<(i64, i64)> { b.chapters.iter().map(|c| (c.1, c.2)).collect() };

    let start = r.whole();
    let problems = support::notices(&mut r.server);
    assert_eq!(
        start.shown,
        [
            row("a", "open", ""),
            row("b", "waiting", ""),
            row("e", "open", "optional")
        ],
        "{start:?}; {problems:#?}"
    );
    assert_eq!(
        start.chapters.first().map(|c| c.0.as_str()),
        Some(format!("{GAME}:hunt").as_str()),
        "{start:?}"
    );
    assert_eq!(counts(&start), [(0, 4)], "{start:?}");
    let mut open = start.open.clone();
    open.sort();
    assert_eq!(
        open,
        [full("a"), full("e")],
        "d is open, a secret kept off ada's machine (R8-6)"
    );

    r.kill_prey();
    let once = r.whole();
    assert_eq!(
        once.shown,
        [row("b", "open", ""), row("c", "open", "")],
        "{once:?}"
    );
    assert_eq!(
        counts(&once),
        [(2, 4)],
        "a and d count, e doesn't: {once:?}"
    );

    r.kill_prey();
    let twice = r.whole();
    assert!(twice.shown.is_empty(), "{twice:?}");
    assert_eq!(counts(&twice), [(4, 4)], "the chapter is done: {twice:?}");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// Q6: a quest that repeats (`repeat: Every(period: "1s")`) resets on the engine's
/// clock: done and claimed, the book looks each minute of play, and with nothing
/// happening it is open again and its claim gone with the round. Done again and left
/// unclaimed, the next reset leaves that round owed to ada (R8-5): her claim after it
/// gives the medal. Done a third time, its claim gives the medal again.
#[test]
fn a_repeating_quest_resets_on_the_engines_clock_and_is_claimed_again() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"daily\", title: \"Daily Hunt\", at: (x: 0, y: 0),
         repeat: Every(period: \"1s\"),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"medal\", kind: Medal(worth: 4))]),
    ],
)
"
    );
    let mut r = boot("hunt", &chapter, KINDS, &[&format!("{GAME}:medals")]);
    let quest = full("daily");
    let won = format!("{GAME}:medals--public");
    let minute = r
        .server
        .with_world(|world| manifold_engine::TickRate::of(world).ticks_for_secs(60.0))
        .unwrap();
    // Ticks pass, nothing happening, until the quest is open again; how many.
    let reset = |r: &mut Rig| -> u64 {
        let mut ticks = 0;
        while ticks <= minute + 80 {
            r.server.step_with(&mut [&mut r.ada], 40).unwrap();
            ticks += 40;
            if r.whole().open.contains(&quest) {
                return ticks;
            }
        }
        let problems = support::notices(&mut r.server);
        panic!(
            "not reset within a minute of play: {:?}; {problems:#?}",
            r.whole()
        );
    };
    let medals = |r: &mut Rig| support::first_int(&mut r.server, r.body, &won);

    r.kill_prey();
    r.claim(&quest);
    let first = r.whole();
    assert_eq!(first.done, vec![quest.clone()], "{first:?}");
    assert_eq!(first.claimed.len(), 1, "{first:?}");
    assert_eq!(medals(&mut r), 4);

    let after = reset(&mut r);
    let book = r.whole();
    assert!(
        book.done.is_empty(),
        "done no more, {after} ticks on: {book:?}"
    );
    assert!(
        book.claimed.is_empty() && book.eligible.is_empty(),
        "{book:?}"
    );

    // Done again, not claimed: the next reset leaves the round owed to ada.
    r.kill_prey();
    assert_eq!(r.whole().done, vec![quest.clone()], "done again");
    reset(&mut r);
    let book = r.whole();
    assert_eq!(book.owed.len(), 1, "{book:?}");
    assert_eq!(
        (book.owed[0].0.as_str(), book.owed[0].2),
        (quest.as_str(), 1)
    );
    r.claim(&quest);
    assert_eq!(medals(&mut r), 8, "an unclaimed round's rewards stay hers");
    assert!(r.whole().owed.is_empty());

    r.kill_prey();
    r.claim(&quest);
    assert_eq!(medals(&mut r), 12, "claimed again");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// Q39: base's `requires_any` is marked `any`, so a game's chapter whose quests make a
/// circle with a way out builds (`gate` needs `side` or `back`, `back` needs `gate`):
/// `side` opens first, then `gate` through it, then `back`.
#[test]
fn a_chapter_whose_circle_has_a_way_out_builds_and_opens_through_it() {
    let chapter = chapter_of(&[
        "id: \"gate\", title: \"Gate\", at: (x: 0, y: 0), requires_any: [\"side\", \"back\"]",
        "id: \"back\", title: \"Back\", at: (x: 1, y: 0), requires: [\"gate\"]",
        "id: \"side\", title: \"Side\", at: (x: 2, y: 0)",
    ]);
    // `boot` builds the game: the circle is accepted.
    let mut r = boot("hunt", &chapter, KINDS, &[]);
    assert_eq!(r.whole().open, [full("side")]);
    r.kill_prey();
    assert_eq!(r.whole().open, [full("gate")]);
    r.kill_prey();
    assert_eq!(r.whole().open, [full("back")]);
    r.kill_prey();
    let book = r.whole();
    assert!(book.open.is_empty(), "{book:?}");
    assert_eq!(book.done.len(), 3, "{book:?}");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// R8-5: rounds owed pile up, one a completion. ada does the daily quest twice,
/// letting each round reset unclaimed, then a third time: her claims take the two
/// rounds owed, then the round done now, a medal each, and a fourth claim gives none.
#[test]
fn a_round_done_again_before_its_claim_owes_one_claim_per_completion() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"daily\", title: \"Daily Hunt\", at: (x: 0, y: 0),
         repeat: Every(\"1s\"),
         tasks: [(id: \"one\", kind: Kill(creature: \"{GAME}:prey\", count: 1))],
         rewards: [(id: \"medal\", kind: Medal(worth: 1))]),
    ],
)
"
    );
    let mut r = boot("hunt", &chapter, KINDS, &[&format!("{GAME}:medals")]);
    let quest = full("daily");
    let won = format!("{GAME}:medals--public");
    let minute = r
        .server
        .with_world(|world| manifold_engine::TickRate::of(world).ticks_for_secs(60.0))
        .unwrap();
    let reset = |r: &mut Rig| {
        let mut ticks = 0;
        while ticks <= minute + 80 {
            r.server.step_with(&mut [&mut r.ada], 40).unwrap();
            ticks += 40;
            if r.whole().open.contains(&quest) {
                return;
            }
        }
        panic!("not reset within a minute of play: {:?}", r.whole());
    };
    let medals = |r: &mut Rig| support::first_int(&mut r.server, r.body, &won);

    for round in 1..=2 {
        r.kill_prey();
        assert_eq!(r.whole().done, vec![quest.clone()], "round {round} done");
        reset(&mut r);
        let owed: Vec<i64> = r.whole().owed.iter().map(|o| o.2).collect();
        assert_eq!(owed, [round], "round {round} owed");
    }
    r.kill_prey();
    for want in 1..=3 {
        r.claim(&quest);
        assert_eq!(medals(&mut r), want, "claim {want}");
    }
    let book = r.whole();
    assert!(book.owed.is_empty(), "{book:?}");
    assert_eq!(book.claimed.len(), 1, "round 3 claimed: {book:?}");
    r.claim(&quest);
    assert_eq!(medals(&mut r), 3, "nothing more");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// R8-6: a secret quest's id is never sent to the player's machine before it is done.
/// `hidden` (`when_done`) takes two kills: after one, nothing ada's client was sent of
/// her book names it, though the server counts it; the second completes it, and her
/// client is sent it with the done.
#[test]
fn a_secret_quests_id_reaches_the_players_machine_only_once_it_is_done() {
    let chapter = format!(
        "Chapter(
    id: \"{GAME}:hunt\",
    title: \"The Hunt\",
    icon: \"base:leather\",
    quests: [
        (id: \"shown\", title: \"Shown\", at: (x: 0, y: 0),
         tasks: [(id: \"two\", kind: Kill(creature: \"{GAME}:prey\", count: 2))]),
        (id: \"hidden\", title: \"Hidden\", at: (x: 1, y: 0), visible: when_done,
         tasks: [(id: \"two\", kind: Kill(creature: \"{GAME}:prey\", count: 2))]),
    ],
)
"
    );
    let mut r = boot("hunt", &chapter, KINDS, &[]);
    let secret = full("hidden");
    let names_secret = |r: &mut Rig| -> bool {
        support::sent(&mut r.server, &r.ada, "base:quest_progress--owner")
            .iter()
            .any(|(_, bytes)| String::from_utf8_lossy(bytes).contains(&secret))
    };
    r.kill_prey();
    r.server.step_with(&mut [&mut r.ada], 10).unwrap();
    let book = r.whole();
    assert_eq!(book.open, [full("shown")], "{book:?}");
    assert_eq!(
        book.counts,
        [(format!("{}/two", full("shown")), 1)],
        "{book:?}"
    );
    assert!(
        !support::sent(&mut r.server, &r.ada, "base:quest_progress--owner").is_empty(),
        "ada's client was sent her book"
    );
    assert!(!names_secret(&mut r), "nothing sent names the secret");

    r.kill_prey();
    r.server.step_with(&mut [&mut r.ada], 10).unwrap();
    let book = r.whole();
    let mut done = book.done.clone();
    done.sort();
    assert_eq!(
        done,
        [secret.clone(), full("shown")],
        "counted on the server: {book:?}"
    );
    assert!(names_secret(&mut r), "done, so revealed: sent");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    r.server.shutdown().unwrap();
}

/// R8-5: a game's chapter whose quest repeats on a period that is no time
/// (`Every("1dd")`) doesn't build: the build stops at the period's text (P0611).
#[test]
fn a_period_that_is_no_time_stops_the_games_build() {
    let chapter =
        chapter_of(&["id: \"daily\", title: \"Daily\", at: (x: 0, y: 0), repeat: Every(\"1dd\")"]);
    let built = std::panic::catch_unwind(|| serve("hunt", &chapter, KINDS, &[]));
    let Err(failed) = built else {
        panic!("a period that is no time built");
    };
    let said = failed
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| failed.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(
        said.contains("P0611") && said.contains("1dd"),
        "the build names P0611 at the period: {said}"
    );
}
