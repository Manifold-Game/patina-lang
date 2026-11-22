//! A data file's text and a text setting, keyed for translation (data-text-keys,
//! `specs/data-text-keys.md`). Against Manifold's real host bundle; without an engine
//! it fails (`review_driver_support/engine.rs`).
//!
//! - The words a mod's data files write for `text` fields are its catalog's, keyed by
//!   their words, each with where it is written: its own kinds' files and a
//!   dependency's kind's (K5), trait values among them, its schema's defaults, and
//!   the text its archetypes write for its components.
//! - A key's first segment is the mod's id, which names its catalog, also for a mod
//!   keyed in a namespace.
//! - On an engine that keys words in data as their writer's (`data_words`, E1), a
//!   `text` field is `Words` in the schema and the reading code takes the engine's
//!   message as it is; without it, the words are shown as written, as before.
//! - On one that keys words written for a `Text`-role field (`component_words`, E2),
//!   a text setting is the engine's message, its default the literal's key; without
//!   it, a string.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_host::{HostBundle, Value};
use patina_interp::scripted::Scripted;
use patina_ir::text::{Template, hash_words, head, key_of};
use patina_manifold::{Backend, Linked};
use review_backend_support::*;

/// The engine's bundle with `features` on, as an engine that has them would say.
fn backend_with(features: &[&str]) -> Arc<Backend> {
    let mut bundle =
        HostBundle::read_manifold_checkout(&engine().expect("an engine")).expect("the host bundle");
    for f in features {
        bundle.description.features.insert((*f).to_string(), true);
    }
    Arc::new(Backend::new(bundle).expect("the backend"))
}

/// The engine's bundle with `features` off, as an engine built before them says (the
/// engine advertises both since data-text-keys E1 and E2).
fn backend_without(features: &[&str]) -> Arc<Backend> {
    let mut bundle =
        HostBundle::read_manifold_checkout(&engine().expect("an engine")).expect("the host bundle");
    for f in features {
        bundle.description.features.remove(*f);
    }
    Arc::new(Backend::new(bundle).expect("the backend"))
}

/// A mod `mod_id` keyed in `namespace` (its id when none), of `scripts` and `data`
/// (path under `data/`, text), built.
fn build_mod(
    backend: &Arc<Backend>,
    mod_id: &str,
    namespace: Option<&str>,
    scripts: &[(&str, &str)],
    data: &[(&str, &str)],
) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_namespace(namespace.map(str::to_string));
    for (path, text) in scripts {
        db.set_file(&format!("scripts/{path}"), text.to_string());
    }
    for (path, text) in data {
        db.set_data(path, text.to_string());
    }
    db.build(mod_id, &Default::default())
}

fn file<'l>(l: &'l Linked, path: &str) -> Option<&'l str> {
    l.data_files
        .iter()
        .find(|(p, _)| p == path)
        .map(|(_, t)| t.as_str())
}

/// The catalog's messages, as (where its words are written, its line).
fn messages(cat: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut at = String::new();
    for line in cat.lines() {
        if let Some(c) = line.strip_prefix("# ") {
            at = c.to_string();
        } else if !line.is_empty() && !line.starts_with('#') {
            out.push((at.clone(), line.to_string()));
        }
    }
    out
}

/// The catalog line of `words` under any key: `text-t<hash> = words`.
fn line_of(words: &str) -> String {
    format!(
        "{} = {words}",
        key_of("text", hash_words(words)).replace('.', "-")
    )
}

const TYPES: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    title: text
    note: text = \"Read me first\"
    quests: [Quest]
}

pub struct Quest {
    id: string
    title: text
    kind: QuestTask
}

pub trait QuestTask {
    fn goal() -> int => 1
}

pub struct Collect: QuestTask {
    count: int = 1
    hint: text = \"Any seeds\"
}

component Book {
    on use(player: Player) {
        player.tell(\"The First Harvest\")
    }
}
";

const HARVEST: &str = "Chapter(
    id: \"game:harvest\",
    title: \"The First Harvest\",
    quests: [
        (id: \"first_seeds\", title: \"Seeds of Change\",
         kind: Collect(count: 16, hint: \"Sixteen seeds\")),
        (id: \"blank\", title: \"\", kind: Collect()),
    ],
)
";

#[test]
fn a_mods_data_words_are_its_catalogs_keyed_by_their_words() {
    let backend = backend_without(&["data_words"]);
    let l = linked(build_mod(
        &backend,
        "game",
        None,
        &[("quests.pta", TYPES)],
        &[("quests/harvest.ron", HARVEST)],
    ));
    let cat = file(&l, "locales/en/patina-text.ftl").expect("a catalog");
    eprintln!("{cat}");
    let got = messages(cat);
    let at = |words: &str| {
        got.iter()
            .filter(|(_, line)| *line == line_of(words))
            .map(|(at, _)| at.as_str())
            .collect::<Vec<_>>()
    };
    // The same words in a script and in data are one message, the script's first.
    assert_eq!(at("The First Harvest").len(), 1, "{cat}");
    assert!(
        !at("The First Harvest")[0].starts_with("data/"),
        "the script's: {cat}"
    );
    // A record's words, a trait value's, each where its file writes it.
    assert_eq!(
        at("Seeds of Change"),
        ["data/quests/harvest.ron, line 5"],
        "{cat}"
    );
    assert_eq!(
        at("Sixteen seeds"),
        ["data/quests/harvest.ron, line 6"],
        "{cat}"
    );
    // The schema's defaults, which the engine fills in as the mod's words.
    assert_eq!(at("Read me first"), ["Chapter.note"], "{cat}");
    assert_eq!(at("Any seeds"), ["Collect.hint"], "{cat}");
    // Empty words are no message: five, and nothing else.
    assert_eq!(got.len(), 5, "{cat}");
    // Without `data_words`, the schema writes words as strings, as before.
    let schema = file(&l, "data/declarations/data_kinds.ron").expect("a schema");
    assert!(schema.contains("(name: \"title\", ty: String)"), "{schema}");
    assert!(!schema.contains("Words"), "{schema}");
}

/// The pack's scripts: its chapter's title is `text`, and it tells a literal.
const PACK: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    title: text
}

component Book {
    on use(player: Player) {
        player.tell(\"Chapter done\")
    }
}
";

const ORCHARD: &str = "Chapter(
    id: \"game:orchard\",
    title: \"The Orchard\",
)
";

#[test]
fn a_dependents_chapter_of_a_packs_kind_is_the_dependents() {
    let backend = backend().expect("an engine");
    // The pack, `base-quests` keyed in `base`: its literal's key is its id's, which
    // names its catalog.
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_namespace(Some("base".to_string()));
    db.set_file("scripts/quests.pta", PACK.to_string());
    let pack = db.build("base-quests", &Default::default());
    let surface = db.interface("base-quests");
    let pack = linked(pack);
    let data: Vec<u8> = pack.pir.data.iter().flatten().copied().collect();
    let has = |needle: &str| data.windows(needle.len()).any(|w| w == needle.as_bytes());
    let want = Template::words("Chapter done").key("base-quests.text");
    assert!(has(&want), "the key is the mod id's: {want}");
    assert!(!has("base.text.t"), "not the namespace's");
    let cat = file(&pack, "locales/en/patina-text.ftl").expect("the pack's catalog");
    assert_eq!(
        messages(cat)
            .iter()
            .map(|(_, l)| l.clone())
            .collect::<Vec<_>>(),
        [line_of("Chapter done")],
        "{cat}"
    );

    // The game writes a chapter of the pack's kind: its words are the game's.
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_interfaces(vec![surface]);
    db.set_file(
        "scripts/farm.pta",
        "component Farm {\n    var n = 0\n}\n".to_string(),
    );
    db.set_data("quests/orchard.ron", ORCHARD.to_string());
    let game = linked(db.build(MOD, &Default::default()));
    let cat = file(&game, "locales/en/patina-text.ftl").expect("the game's catalog");
    assert_eq!(
        messages(cat),
        [(
            "data/quests/orchard.ron, line 3".to_string(),
            line_of("The Orchard")
        )],
        "{cat}"
    );
}

const BOARD: &str = "component Board {
    let label: text = \"Welcome\"
    let size = 1
    sync var shown: text = \"Closed\"

    on use(player: Player) {
        player.tell(label)
    }
}
";

/// An archetype carrying the board, with words for its setting and its synced var,
/// and a patch of another archetype that gives the setting words of its own.
const SIGN: &str = "Archetype(id: \"game:sign\", persistence: Saved,
    components: {
        \"manifold-sim:position\": (),
        \"game:board--settings\": (label: \"Mind the gap\", size: 3),
        \"game:board--public\": (shown: \"Open\"),
        \"game:other--settings\": (label: \"Not the board's\"),
    })
";

const POST: &str = "[
    Patch(target: \"game:post\", ops: [
        Merge(path: [\"components\"], value: {
            \"game:board--settings\": (label: \"Patched words\"),
        }),
    ]),
]
";

#[test]
fn the_text_an_archetype_writes_for_a_component_is_the_catalogs() {
    let backend = backend().expect("an engine");
    let l = linked(build_mod(
        &backend,
        "game",
        None,
        &[("board.pta", BOARD)],
        &[
            ("archetypes/sign.ron", SIGN),
            ("archetypes/post.update.ron", POST),
        ],
    ));
    let cat = file(&l, "locales/en/patina-text.ftl").expect("a catalog");
    eprintln!("{cat}");
    let got = messages(cat);
    let want = [
        ("Board.label", "Welcome"),
        ("Board.shown", "Closed"),
        ("data/archetypes/sign.ron, line 4", "Mind the gap"),
        ("data/archetypes/sign.ron, line 5", "Open"),
        ("data/archetypes/post.update.ron, line 4", "Patched words"),
    ];
    for (at, words) in want {
        assert!(
            got.contains(&(at.to_string(), line_of(words))),
            "{words} at {at}: {cat}"
        );
    }
    // A component the mod has none of isn't its to say.
    assert!(!cat.contains("Not the board"), "{cat}");
    assert_eq!(got.len(), want.len(), "{cat}");
}

/// A kind of one text field, and a reader that keeps what it reads in a text var.
const SIGNS: &str = "pub data Sign in \"signs/\"

pub struct Sign {
    id: string
    words: text
}

component Reader {
    var shown: text = \"\"

    on use(other) {
        for s in data.all(Sign) {
            shown = s.words
        }
    }
}
";

/// `data-kinds.entries` gives one sign, `words` its canonical bytes; and its revision.
fn one_sign(h: &mut Scripted, words: Vec<u8>) {
    h.on("manifold:storage/data-kinds#entries", move |cx, args| {
        let rp = args[2].i32() as u32;
        let key = "game:hello";
        let k = cx.alloc(key.as_bytes());
        let b = cx.alloc(&words);
        let mut table = Vec::new();
        for v in [k, key.len() as u32, b, words.len() as u32] {
            table.extend_from_slice(&v.to_le_bytes());
        }
        let at = cx.alloc(&table);
        cx.u8(rp, 0);
        cx.u32(rp + 4, at);
        cx.u32(rp + 8, 1);
        Ok(vec![])
    });
    h.on("manifold:storage/data-kinds#revision", |_, _| {
        Ok(vec![patina_interp::Val::I64(1)])
    });
}

/// The reader's `shown` after one use, its sign's `words` being `field`.
fn shown_after(backend: &Arc<Backend>, field: Vec<u8>) -> Vec<u8> {
    let l = linked(build_mod(
        backend,
        "game",
        None,
        &[("signs.pta", SIGNS)],
        &[],
    ));
    let decls = declared(backend, &l);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("reader")), default_of(&decls, "reader"));
    one_sign(&mut h, field);
    let mut run = Run::new(&l, h);
    run.dispatch("Reader", "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part("reader"))].clone()
}

#[test]
fn with_data_words_a_text_field_is_the_engines_message() {
    // The engine's message for the sign's words, keyed as its writer's.
    let message = head(&Template::words("Hello").key("orchard-game.text"), 0);
    let mut field = Vec::new();
    varint(message.len() as u64, &mut field);
    field.extend_from_slice(&message);

    let words = backend_with(&["data_words"]);
    let l = linked(build_mod(
        &words,
        "game",
        None,
        &[("signs.pta", SIGNS)],
        &[],
    ));
    let schema = file(&l, "data/declarations/data_kinds.ron").expect("a schema");
    assert!(schema.contains("(name: \"words\", ty: Words)"), "{schema}");
    assert!(
        l.pir.function(patina_ir::text::PLAIN).is_none(),
        "nothing is wrapped"
    );
    // Taken as it is: the var holds the engine's message.
    assert_eq!(shown_after(&words, field.clone()), field);

    // Without it: the words, shown as written in every language.
    let before = backend_without(&["data_words"]);
    let l = linked(build_mod(
        &before,
        "game",
        None,
        &[("signs.pta", SIGNS)],
        &[],
    ));
    assert!(l.pir.function(patina_ir::text::PLAIN).is_some());
    let form = before.text_form("game").expect("text");
    let plain = patina_ir::text::plain(&form, "Hello");
    let mut want = Vec::new();
    varint(plain.len() as u64, &mut want);
    want.extend_from_slice(&plain);
    assert_eq!(
        shown_after(&before, Bytes::default().text("Hello").done()),
        want
    );
}

fn kind_name(v: &Value) -> String {
    match v {
        Value::Variant(n, _) => n.clone(),
        other => format!("{other:?}"),
    }
}

fn roles(decls: &Value) -> Vec<(String, String, String)> {
    items(at(decls, "script.field_roles"))
        .iter()
        .map(|r| {
            (
                text(at(r, "component")).to_string(),
                text(at(r, "field")).to_string(),
                kind_name(at(r, "role")),
            )
        })
        .collect()
}

#[test]
fn with_component_words_a_text_setting_is_the_engines_message() {
    let words = backend_with(&["component_words"]);
    let l = linked(build_mod(
        &words,
        "game",
        None,
        &[("board.pta", BOARD)],
        &[],
    ));
    let decls = declared(&words, &l);
    let schema = schema_of(&decls, "board--settings");
    let label = &schema.iter().find(|(n, _)| n == "label").expect("label").1;
    assert_eq!(kind_name(label), "List", "{label:?}");
    assert!(
        roles(&decls).contains(&(
            "board--settings".to_string(),
            "label".to_string(),
            "Text".to_string()
        )),
        "{:?}",
        roles(&decls)
    );
    // Its default is its words' message: the literal's key, in the catalog already.
    let message = head(&Template::words("Welcome").key("game.text"), 0);
    let mut label_bytes = Vec::new();
    varint(message.len() as u64, &mut label_bytes);
    label_bytes.extend_from_slice(&message);
    let default = default_of(&decls, "board--settings");
    assert!(
        default.starts_with(&label_bytes),
        "{default:?} starts with {label_bytes:?}"
    );
    assert!(
        l.pir.function(patina_ir::text::PLAIN).is_none(),
        "a setting isn't wrapped"
    );

    // Without it: a string of its words, wrapped as a run reads it.
    let before = backend_without(&["component_words"]);
    let l = linked(build_mod(
        &before,
        "game",
        None,
        &[("board.pta", BOARD)],
        &[],
    ));
    let decls = declared(&before, &l);
    let schema = schema_of(&decls, "board--settings");
    let label = &schema.iter().find(|(n, _)| n == "label").expect("label").1;
    assert_eq!(kind_name(label), "String", "{label:?}");
    assert!(
        !roles(&decls)
            .iter()
            .any(|(c, f, _)| c == "board--settings" && f == "label")
    );
    assert!(
        default_of(&decls, "board--settings").starts_with(&Bytes::default().text("Welcome").done())
    );
    assert!(l.pir.function(patina_ir::text::PLAIN).is_some());
}
