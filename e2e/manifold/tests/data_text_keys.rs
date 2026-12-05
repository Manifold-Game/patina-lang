//! data-text-keys in the engine (`specs/data-text-keys.md`, engine asks E1): a game's
//! chapter of base-quests' kind, its title read in a second language.
//!
//! base-quests declares `Chapter.title: text`, so on an engine with `data_words` its
//! schema writes the field `Words`. A game writes a chapter of base's kind
//! (`data/quests/hunt.ron`, K5): its build gathers the chapter's words into the game's
//! catalog (`locales/en/patina-text.ftl`), and the game ships a second language
//! (`locales/fr/`) with the same keys. The engine keys each title as its writer's at
//! load: the bytes base's code reads for the chapter (`data.all(Chapter)` reads the
//! kind's frozen entries) hold the game's key, which an English reader's catalogs give
//! as the game's words and a French reader's as the translation.
//!
//! What no catalog has is shown as written: a data pack's chapter of base's kind, and
//! the words the data pack's patch writes for a quest of the game's chapter.

mod support;

use manifold_l10n_types::LocalizedText;
use manifold_mod_test::ModTest;
use support::{Session, base_packs, home, varint, write};

const GAME: &str = "patina-e2e-titles";
const PACK: &str = "patina-e2e-titles-pack";

/// A string or a byte list at `at`: its length, then its bytes.
fn bytes_at(b: &[u8], at: &mut usize) -> Vec<u8> {
    let n = varint(b, at) as usize;
    let s = b[*at..*at + n].to_vec();
    *at += n;
    s
}

/// A chapter's title and its quests' titles, from its canonical bytes in base's
/// schema (`Chapter`: `title: Words`, `icon: Key`, `order: Int`, `version: Int`,
/// `quests: [Quest]`; each `Quest` its `id`, `was`, `title: Words`, then fields this
/// reads past).
fn titles(entry: &[u8]) -> (LocalizedText, Vec<LocalizedText>) {
    let message = |b: Vec<u8>| -> LocalizedText {
        postcard::from_bytes(&b).expect("a Words field is a postcard LocalizedText")
    };
    let mut at = 0;
    let title = message(bytes_at(entry, &mut at));
    bytes_at(entry, &mut at); // icon
    varint(entry, &mut at); // order
    varint(entry, &mut at); // version
    let mut quests = Vec::new();
    // One quest a chapter in this test: its id, its `was`, then its title.
    if varint(entry, &mut at) > 0 {
        bytes_at(entry, &mut at); // id
        for _ in 0..varint(entry, &mut at) {
            bytes_at(entry, &mut at);
        }
        quests.push(message(bytes_at(entry, &mut at)));
    }
    (title, quests)
}

/// The game's catalogs in `locale`, as a reader's machine reads them: the build's
/// English and the shipped translations, beside the engine's.
fn reader(game: &std::path::Path, locale: &str) -> manifold_l10n::Localizer {
    let mut files = Vec::new();
    for lang in ["en", "fr"] {
        let path = game.join(format!("locales/{lang}/patina-text.ftl"));
        files.push(manifold_l10n::CatalogFile {
            locale: lang.into(),
            name: "patina-text.ftl".into(),
            source: std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display())),
        });
    }
    let mut catalogs = manifold_l10n::Catalogs::with_engine();
    catalogs.add_mod(GAME, "en", files);
    manifold_l10n::Localizer::new(&catalogs, locale, true)
}

#[test]
fn a_games_chapter_title_reads_in_a_second_language() {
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
default_locale = \"en\"
side = \"both\"
kind = \"game-module\"
wasm = \"titles.component.wasm\"
data_format = 1

[deps]
base-quests = \"^0.4\"
base-items = \"^0.1\"
base-player = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "data/quests/hunt.ron",
        &format!(
            "// A chapter of base's kind (`Chapter`): its words are the game's.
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
        "data/quests/trail.ron",
        &format!(
            "Chapter(
    id: \"{GAME}:trail\",
    title: \"The Trail\",
    icon: \"base:leather\",
    quests: [
        (id: \"tracks\", title: \"Fresh Tracks\", at: (x: 0, y: 0),
         tasks: [(id: \"one\", kind: Kill(creature: \"base:player\", count: 1))]),
    ],
)
"
        ),
    );
    write(
        &game,
        "scripts/titles.pta",
        "// The game's text is its chapters' words.\ncomponent Marker {\n    var n = 0\n}\n",
    );
    let base = base_packs(&["base-quests", "base-items", "base-player"]);
    Session::open(&game, &base)
        .build()
        .expect("the game's chapters check against base's Chapter");

    // The build's catalog has the chapters' words, keyed by the game's id; the game
    // ships them in French too.
    let en = std::fs::read_to_string(game.join("locales/en/patina-text.ftl"))
        .expect("the build writes the game's catalog");
    let hunt_key = support::text_key(&game, GAME, "The Hunt");
    assert!(
        hunt_key.starts_with(&format!("{GAME}.text.t")),
        "{hunt_key}"
    );
    let fr = en
        .replace("= The Hunt", "= La Chasse")
        .replace("= First Blood", "= Premier Sang")
        .replace("= The Trail", "= La Piste");
    assert_ne!(en, fr, "the catalog has the chapters' words:\n{en}");
    write(&game, "locales/fr/patina-text.ftl", &fr);

    // A data pack writes a chapter of base's kind and patches a quest's title of the
    // game's: no catalog of the pack's has their words.
    let pack = tmp.path().join(PACK);
    write(
        &pack,
        "mod.toml",
        &format!(
            "[package]
id = \"{PACK}\"
name = \"{PACK}\"
display_name = \"{PACK}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1

[deps]
base-quests = \"^0.4\"
"
        ),
    );
    write(
        &pack,
        "data/quests/camp.ron",
        &format!(
            "Chapter(id: \"{PACK}:camp\", title: \"Making Camp\", icon: \"base:leather\", quests: [])\n"
        ),
    );
    write(
        &pack,
        "data/quests/trail.update.ron",
        &format!(
            "[Patch(target: \"{GAME}:trail\", ops: [Set(path: [\"quests[0]\", \"title\"], value: \"Old Tracks\")])]\n"
        ),
    );

    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&pack)
        .boot()
        .expect("the game, base-quests and the pack boot");
    let data = booted.engine().data();
    let kind = data
        .guest_kind("base:chapter")
        .expect("base-quests' kind of chapter");
    let entry = |key: &str| {
        titles(
            &kind
                .by_key(key)
                .unwrap_or_else(|| panic!("no chapter {key}: {:?}", kind.keys()))
                .bytes,
        )
    };

    // The title base's code reads for the game's chapter is the game's key, and so
    // is its quest's.
    let (hunt, hunt_quests) = entry(&format!("{GAME}:hunt"));
    assert_eq!(hunt, LocalizedText::new(hunt_key.clone()));
    assert_eq!(
        hunt_quests,
        [LocalizedText::new(support::text_key(
            &game,
            GAME,
            "First Blood"
        ))]
    );

    // Each reader's machine gives it in its reader's language.
    let (english, french) = (reader(&game, "en"), reader(&game, "fr"));
    assert_eq!(english.format(&hunt), "The Hunt");
    assert_eq!(french.format(&hunt), "La Chasse");
    assert_eq!(french.format(&hunt_quests[0]), "Premier Sang");

    // The data pack's patch: its words, which no catalog has, shown as written in
    // every language; the chapter's own title is still the game's.
    let (trail, trail_quests) = entry(&format!("{GAME}:trail"));
    assert_eq!(french.format(&trail), "La Piste");
    assert_eq!(trail_quests, [LocalizedText::plain("Old Tracks")]);
    assert_eq!(french.format(&trail_quests[0]), "Old Tracks");

    // The data pack's own chapter: shown as written.
    let (camp, _) = entry(&format!("{PACK}:camp"));
    assert_eq!(camp, LocalizedText::plain("Making Camp"));
    assert_eq!(french.format(&camp), "Making Camp");
}
