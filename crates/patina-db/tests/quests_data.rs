//! Rung 13, stage 3: a kind of data file the scripts declare, checked like code
//! [Q2, Q6]. The chapter of `examples/scripts/11-questbook` and its mistake `u2.ron`
//! against the questbook's data structs (declared here without the code that
//! later stages build), and each check's words.

mod review_sema_support;
use review_sema_support::{Out, Seen, assets, backend, read};

use patina_db::Db;

/// The questbook's data structs, as `quests.pta`, `tasks.pta` and `rewards.pta`
/// declare them, without their functions.
const TYPES: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    title: string
    icon: Item
    order: int = 0
    quests: [Quest]
}

pub struct MapAt {
    x: int
    y: int
}

pub enum Visible { always, when_open, when_done }

pub struct Quest {
    id: string
    was: [string] = []
    title: string
    at: MapAt
    requires: [ref Quest] = []
    requires_any: [ref Quest] = []
    visible: Visible = .always
    optional: bool = false
    tasks: [TaskEntry]
    rewards: [Reward] = []
}

pub struct TaskEntry {
    id: string
    was: [string]? = none
    kind: QuestTask
}

pub struct Reward {
    id: string
    kind: QuestReward
}

pub trait QuestTask {
    fn goal() -> int => 1
}

pub trait QuestReward {
    fn worth() -> int => 1
}

pub struct Collect: QuestTask {
    item: Item
    count: int = 1
}

pub struct Kill: QuestTask {
    creature: Archetype
    count: int = 1
}

pub struct Items: QuestReward {
    item: Item
    count: int = 1
}

pub struct CoinReward: QuestReward {
    amount: int
}

component Book {
    var n = 0
}
";

const FOLDER: &str = "examples/scripts/11-questbook";

fn build(data: &[(&str, &str)]) -> Option<Out> {
    build_types(TYPES, data)
}

/// [`build`] with the data structs `types`.
fn build_types(types: &str, data: &[(&str, &str)]) -> Option<Out> {
    let backend = backend()?;
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", types.to_string());
    for (path, text) in data {
        db.set_data(path, text.to_string());
    }
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

fn errors(o: &Out) -> Vec<(u32, String, &'static str, String)> {
    o.errors()
        .into_iter()
        .map(|e: Seen| (e.line, e.token, e.code, e.message))
        .collect()
}

#[test]
fn the_harvest_chapter_checks_and_its_kind_is_declared() {
    let Some(o) = build(&[(
        "quests/harvest.ron",
        &read(&format!("{FOLDER}/harvest.quest.ron")),
    )]) else {
        return;
    };
    o.clean();
    let linked = o.build.linked.as_ref().unwrap();
    let (path, schema) = linked
        .data_files
        .iter()
        .find(|(p, _)| p == "data/declarations/data_kinds.ron")
        .expect("the schema is written");
    assert_eq!(path, "data/declarations/data_kinds.ron");
    for line in [
        "(name: \"chapter\", dir: \"quests\", root: \"Chapter\"),",
        "Struct(name: \"Chapter\", fields: [",
        "(name: \"icon\", ty: Key(\"manifold:item-kind\")),",
        "(name: \"order\", ty: Int, default: Some(\"0\")),",
        "(name: \"quests\", ty: List(Named(\"Quest\"))),",
        "(name: \"requires\", ty: List(String), default: Some(\"[]\")),",
        "(name: \"visible\", ty: Named(\"Visible\"), default: Some(\"always\")),",
        "(name: \"kind\", ty: Trait(\"QuestTask\")),",
        "Struct(name: \"Kill\", offers: [\"QuestTask\"], fields: [",
        "(name: \"creature\", ty: Key(\"manifold:archetype\")),",
        "Enum(name: \"Visible\", cases: [(name: \"always\"), (name: \"when_open\"), (name: \"when_done\")]),",
        "Trait(name: \"QuestTask\"),",
    ] {
        assert!(schema.contains(line), "{line}\n---\n{schema}");
    }
    // A root's id is the entry's key, not a field.
    let chapter = schema.split("Struct(name: \"Chapter\"").nth(1).unwrap();
    let chapter = chapter.split("]),").next().unwrap();
    assert!(!chapter.contains("\"id\""), "{chapter}");
}

#[test]
fn u2_quests_that_require_each_other() {
    let Some(o) = build(&[(
        "quests/harvest.ron",
        &read(&format!("{FOLDER}/mistakes/u2.ron")),
    )]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.line, e.token.as_str(), e.code, e.message.as_str()),
        (
            9,
            "night_gardener",
            "P0619",
            "first_seeds requires night_gardener, which requires first_seeds."
        )
    );
    assert_eq!(
        e.help,
        "Quests can't depend on each other in a circle: neither could ever come first."
    );
    assert_eq!(e.file, "data/quests/harvest.ron");
}

const ONE: &str = "Chapter(
    id: \"game:one\",
    title: \"One\",
    icon: \"game:wheat\",
    quests: [
        (id: \"a\", title: \"A\", at: (x: 0, y: 0), tasks: [(id: \"t\", kind: Collect(item: \"base:bread\"))]),
        QUEST
    ],
)
";

fn with(quest: &str) -> String {
    ONE.replace("QUEST", quest)
}

#[test]
fn each_mistake_in_a_record_at_its_place() {
    for (quest, want) in [
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], reqires: [\"a\"]),",
            (7, "reqires", "P0612", "`Quest` has no field `reqires`"),
        ),
        (
            "(id: \"b\", title: \"B\", tasks: []),",
            (7, "(", "P0613", "`Quest` needs `at`"),
        ),
        (
            "(id: \"b\", title: 3, at: (x: 1, y: 0), tasks: []),",
            (7, "3", "P0611", "`title` is text, as a string"),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [(id: \"t\", kind: CoinReward(amount: 2))]),",
            (
                7,
                "CoinReward",
                "P0614",
                "`CoinReward` doesn't offer `QuestTask`",
            ),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [(id: \"t\", kind: Colect(item: \"base:bread\"))]),",
            (7, "Colect", "P0614", "there is no struct `Colect`"),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [(id: \"t\", kind: Collect(item: \"base:bred\"))]),",
            (7, "base:bred", "P0615", "there is no item `base:bred`"),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"aa\"]),",
            (7, "aa", "P0618", "there is no quest `aa` in this chapter"),
        ),
        (
            "(id: \"a\", title: \"B\", at: (x: 1, y: 0), tasks: []),",
            (
                7,
                "a",
                "P0617",
                "two quests have the id `a` in this chapter",
            ),
        ),
        (
            "(id: \"b/c\", title: \"B\", at: (x: 1, y: 0), tasks: []),",
            (
                7,
                "b/c",
                "P0620",
                "an id can't hold `/`: it joins an entry's key to a record's id",
            ),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [(id: \"t\", kind: Collect(item: \"base:bread\")), (id: \"t\", kind: Collect(item: \"base:bread\"))]),",
            (
                7,
                "t",
                "P0617",
                "two task entries have the id `t` in this quest",
            ),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], visible: when_shut),",
            (7, "when_shut", "P0611", "`Visible` has no case `when_shut`"),
        ),
    ] {
        let Some(o) = build(&[("quests/one.ron", &with(quest))]) else {
            return;
        };
        let got = errors(&o);
        assert_eq!(
            got,
            [(want.0, want.1.to_string(), want.2, want.3.to_string())],
            "{quest}"
        );
    }
}

#[test]
fn a_near_name_is_offered() {
    let Some(o) = build(&[(
        "quests/one.ron",
        &with(
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"aa\"], reqires: []),",
        ),
    )]) else {
        return;
    };
    let helps: Vec<String> = o.errors().into_iter().map(|e| e.help).collect();
    // In the order they are written.
    assert_eq!(helps, ["did you mean `a`?", "did you mean `requires`?"]);
}

#[test]
fn an_entry_is_in_its_mods_namespace() {
    let Some(o) = build(&[(
        "quests/one.ron",
        &ONE.replace("game:one", "other:one").replace("QUEST", ""),
    )]) else {
        return;
    };
    assert_eq!(
        errors(&o),
        [(
            2,
            "other:one".to_string(),
            "P0616",
            "an entry's id is `game:<name>`, in this mod's own namespace".to_string()
        )]
    );
}

#[test]
fn a_longer_circle_and_one_across_chapters() {
    let three = "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"c\"]),
        (id: \"c\", title: \"C\", at: (x: 2, y: 0), tasks: [], requires_any: [\"d\"]),
        (id: \"d\", title: \"D\", at: (x: 3, y: 0), tasks: [], requires: [\"b\"]),";
    let Some(o) = build(&[("quests/one.ron", &with(three))]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        e.message,
        "b requires c, which requires_any d, which requires b."
    );
    assert_eq!(
        e.help,
        "Quests can't depend on each other in a circle: none of them could ever come first."
    );
    // Across two chapters, by `<chapter>/<id>`.
    let two = "Chapter(id: \"game:two\", title: \"Two\", icon: \"game:wheat\", quests: [
        (id: \"z\", title: \"Z\", at: (x: 0, y: 0), tasks: [], requires: [\"game:one/b\"]),
    ])";
    let one =
        with("(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"game:two/z\"]),");
    let Some(o) = build(&[("quests/one.ron", &one), ("quests/two.ron", two)]) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.line, e.token.as_str()), (7, "game:two/z"));
    assert_eq!(e.message, "b requires z, which requires b.");
    // A missing one across chapters.
    let one =
        with("(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"game:two/y\"]),");
    let Some(o) = build(&[("quests/one.ron", &one), ("quests/two.ron", two)]) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e[0].message, "there is no quest `y` in `game:two`");
}

#[test]
fn a_struct_from_data_is_not_written_in_code() {
    let backend = match backend() {
        Some(b) => b,
        None => return,
    };
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", TYPES.to_string());
    db.set_file(
        "scripts/x.pta",
        "component X {\n    var n = 0\n    fn f() {\n        let t = TaskEntry(id: \"a\", kind: Collect(item: @base:bread))\n    }\n}\n".to_string(),
    );
    let build = db.build("game", &Default::default());
    let o = Out { db, build };
    let e = o.only();
    assert_eq!(
        (e.line, e.token.as_str(), e.code),
        (4, "TaskEntry", "P0433")
    );
    assert_eq!(
        e.message,
        "a `TaskEntry` comes from data in this compiler: code reads one, and can't write one"
    );
}

#[test]
fn a_run_reads_every_entry_of_a_kind() {
    let backend = match backend() {
        Some(b) => b,
        None => return,
    };
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", TYPES.to_string());
    db.set_file(
        "scripts/reader.pta",
        "component Reader {
    var quests = 0
    var tasks = 0
    on use(user: Player) {
        for c in data.all(Chapter) {
            for q in c.quests {
                quests += 1
                tasks += q.tasks.count
            }
        }
    }
}
"
        .to_string(),
    );
    db.set_data(
        "quests/harvest.ron",
        read(&format!("{FOLDER}/harvest.quest.ron")),
    );
    let build = db.build("game", &Default::default());
    let o = Out { db, build };
    o.clean();
    let pir = o.pir("Reader.use");
    assert!(pir.contains("patina.data.all.0"), "{pir}");
}

#[test]
fn data_all_names_a_kind() {
    let backend = match backend() {
        Some(b) => b,
        None => return,
    };
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", TYPES.to_string());
    db.set_file(
        "scripts/reader.pta",
        "component Reader {\n    var n = 0\n    on use(user: Player) {\n        for q in data.all(Quest) { n += 1 }\n    }\n}\n".to_string(),
    );
    let build = db.build("game", &Default::default());
    let o = Out { db, build };
    let e = o.only();
    assert_eq!((e.code, e.token.as_str()), ("P0912", "Quest"));
    assert_eq!(e.message, "`Quest` is no kind of data this mod declares");
}

#[test]
fn a_run_builds_a_list_and_returns_it() {
    let backend = match backend() {
        Some(b) => b,
        None => return,
    };
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", TYPES.to_string());
    db.set_file(
        "scripts/reader.pta",
        "component Reader {
    var n = 0
    fn first_quests() -> [Quest] {
        var out: [Quest] = []
        for c in data.all(Chapter) {
            for q in c.quests {
                if q.requires.count == 0 { out.add(q) }
            }
        }
        return out
    }
    on use(user: Player) {
        for q in first_quests() { n += q.tasks.count }
    }
}
"
        .to_string(),
    );
    let build = db.build("game", &Default::default());
    let o = Out { db, build };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert!(got.is_empty(), "{got:#?}");
    assert!(o.build.linked.is_some());
}

#[test]
fn maps_keyed_by_strings_and_players_build() {
    let backend = match backend() {
        Some(b) => b,
        None => return,
    };
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file(
        "scripts/book.pta",
        "component Book {
    sync var done: [string: Moment] = [:]
    var seen: [Player: int] = [:]
    var n = 0
    on use(user: Player) {
        seen[user] = (seen[user] ?? 0) + 1
        let key: string = \"first/{user.id}\"
        if !done.contains(key) { done[key] = now() }
        for p, times in seen {
            if p.online { n += times }
        }
        for k in done.keys {
            if k == key { n += 1 }
        }
    }
}
"
        .to_string(),
    );
    let build = db.build("game", &Default::default());
    let o = Out { db, build };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert!(got.is_empty(), "{got:#?}");
    assert!(o.build.linked.is_some());
}

#[test]
fn a_run_reads_the_kinds_revision_and_an_entitys_players() {
    let backend = match backend() {
        Some(b) => b,
        None => return,
    };
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", TYPES.to_string());
    db.set_file(
        "scripts/progress.pta",
        "component Progress {
    sync(owner) var open: [string: int] = [:]
    sync(owner) var eligible: [string: Moment] = [:]
    on use(user: Player) {
        let revision = data.revision(Chapter)
        for c in data.all(Chapter) {
            for q in c.quests { open[q.id] = revision }
        }
        for p in entity.players {
            if p.online { eligible[\"done/{p.id}\"] = now() }
        }
    }
}
"
        .to_string(),
    );
    let build = db.build("game", &Default::default());
    let o = Out { db, build };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert!(got.is_empty(), "{got:#?}");
    let linked = o.build.linked.as_ref().expect("it links");
    // The imports the two reads make.
    let names = |n: &str| linked.core.windows(n.len()).any(|w| w == n.as_bytes());
    assert!(names("manifold:storage/data-kinds"), "imports data-kinds");
    assert!(names("revision"), "imports data-kinds.revision");
    assert!(names("manifold:entity/teams"), "imports teams");
    assert!(names("members"), "imports teams.members");
    // The quests' ids and `ref`s made full as the chapters are read.
    assert!(names("patina.data.full_id"), "makes ids full");
}

/// The mod's quests with one more script.
fn with_script(text: &str) -> Option<Out> {
    let backend = backend()?;
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", TYPES.to_string());
    db.set_file("scripts/claims.pta", text.to_string());
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

#[test]
fn a_request_carries_a_record_an_optional_and_a_default() {
    let Some(o) = with_script(
        "component Claims {
    var claimed = 0
    on request claim(player: Player, quest: Quest, choice: int? = none, times: int = 1) {
        if let c = choice { claimed += c }
        claimed += quest.tasks.count * times
    }
}
",
    ) else {
        return;
    };
    assert!(errors(&o).is_empty(), "{:#?}", errors(&o));
    let linked = o.build.linked.as_ref().expect("it links");
    let names = |n: &str| linked.core.windows(n.len()).any(|w| w == n.as_bytes());
    // The quest found by its id among the chapters' quests.
    assert!(names("patina.data.find.Quest"));
    assert!(names("patina.data.all.0"));
}

#[test]
fn what_a_request_cannot_carry() {
    let Some(o) = with_script(
        "component Claims {
    var n = 0
    on request a(player: Player, task: TaskEntry) { n += 1 }
    on request b(player: Player, x: int = 1, y: int) { n += y }
    on request c(player: Player, quest: Quest = \"q\") { n += 1 }
    on request d(player: Player, x: int = true) { n += x }
}
",
    ) else {
        return;
    };
    assert_eq!(
        errors(&o),
        [
            (
                3,
                "TaskEntry".to_string(),
                "P0512",
                "a request's values are numbers, bools, strings, enum cases, optionals of those, places, entities and data records in this compiler".to_string()
            ),
            (
                4,
                "y".to_string(),
                "P0512",
                "`y` comes after a value with a default, so it needs one too: values are sent in order".to_string()
            ),
            (
                5,
                "\"q\"".to_string(),
                "P0512",
                "a record a request carries takes no default: it is found by the id sent".to_string()
            ),
            (
                6,
                "true".to_string(),
                "P0512",
                "a request's default is an int written out".to_string()
            ),
        ]
    );
}

// ---- versioning-1: old names in data (Q7, O5) -----------------------------------------

/// What one error says: its line, token, code, message, help and fix.
fn said(e: &Seen) -> (u32, &str, &'static str, &str, &str, &str) {
    (
        e.line,
        e.token.as_str(),
        e.code,
        e.message.as_str(),
        e.help.as_str(),
        e.fix.as_str(),
    )
}

/// O5: a case renamed with `was`. Data written with the old name is still an error,
/// since the engine reads data by today's cases, and it names the case now, with a
/// fix.
#[test]
fn an_old_case_in_data_names_the_case_now() {
    let types = TYPES.replace(
        "pub enum Visible { always, when_open, when_done }",
        "pub enum Visible { always, when_open was opened, when_done }",
    );
    let Some(o) = build_types(
        &types,
        &[(
            "quests/one.ron",
            &with("(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], visible: opened),"),
        )],
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        said(&e),
        (
            7,
            "opened",
            "P0611",
            "`Visible` has no case `opened`",
            "`opened` is `when_open` now: the engine reads data by today's names",
            "Use when_open"
        )
    );
    assert!(o.fixed().contains("visible: when_open)"), "{}", o.fixed());
}

/// Q7: a struct renamed with `was`. Data that writes its old name names it now, with
/// a fix.
#[test]
fn an_old_struct_name_in_data_names_the_struct_now() {
    let types = TYPES.replace(
        "pub struct Collect: QuestTask {",
        "pub struct Gather: QuestTask was Collect {",
    );
    let Some(o) = build_types(&types, &[("quests/one.ron", &with(""))]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        said(&e),
        (
            6,
            "Collect",
            "P0614",
            "there is no struct `Collect`",
            "`Collect` is `Gather` now: the engine reads data by today's names",
            "Use Gather"
        )
    );
    assert!(
        o.fixed().contains("kind: Gather(item: \"base:bread\")"),
        "{}",
        o.fixed()
    );
}

/// Q7: a quest renamed, its old id in its `was`. A `ref` to the old id is still an
/// error, since the engine resolves refs by today's ids, and it names the id now,
/// with a fix; written across chapters, the fix keeps the chapter.
#[test]
fn a_ref_to_a_renamed_records_old_id_names_its_id_now() {
    let one =
        with("(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"first\"]),")
            .replace("(id: \"a\", title", "(id: \"a\", was: [\"first\"], title");
    let two = "Chapter(
    id: \"game:two\",
    title: \"Two\",
    icon: \"game:wheat\",
    quests: [
        (id: \"z\", title: \"Z\", at: (x: 0, y: 0), tasks: [], requires: [\"game:one/first\"]),
    ],
)
";
    let Some(o) = build(&[("quests/one.ron", &one), ("quests/two.ron", two)]) else {
        return;
    };
    let got: Vec<_> = o
        .errors()
        .iter()
        .map(|e| {
            let (line, token, code, message, help, fix) = said(e);
            (
                e.file.clone(),
                line,
                token.to_string(),
                code,
                message.to_string(),
                help.to_string(),
                fix.to_string(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                "data/quests/one.ron".to_string(),
                7,
                "first".to_string(),
                "P0618",
                "there is no quest `first` in this chapter".to_string(),
                "`first` is `a` now: it lists the old id in `was`".to_string(),
                "Use a".to_string()
            ),
            (
                "data/quests/two.ron".to_string(),
                6,
                "game:one/first".to_string(),
                "P0618",
                "there is no quest `first` in `game:one`".to_string(),
                "`first` is `a` now: it lists the old id in `was`".to_string(),
                "Use game:one/a".to_string()
            ),
        ]
    );
    assert!(o.fixed().contains("requires: [\"a\"]"), "{}", o.fixed());
}

/// A reader calling through each task's kind, as `TYPES` and `extra` declare.
fn goal_reader(extra: &str, also: &str) -> Option<Out> {
    let backend = backend()?;
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", format!("{TYPES}{extra}"));
    db.set_file(
        "scripts/reader.pta",
        format!(
            "component Reader {{
    var goals = 0
    on use(user: Player) {{
        for c in data.all(Chapter) {{
            for q in c.quests {{
                for t in q.tasks {{
                    goals += t.kind.goal()
                }}
            }}
        }}
{also}    }}
}}
"
        ),
    );
    db.set_data(
        "quests/harvest.ron",
        read(&format!("{FOLDER}/harvest.quest.ron")),
    );
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

/// A kind the mod keeps holds its trait values decoded (trait-values-in-data): its
/// read works each one out once a revision (`patina.data.offer.<trait>`), and a call
/// through one neither compares a struct's name nor decodes the struct where it is
/// called.
#[test]
fn a_kept_kinds_trait_values_are_decoded_once_a_revision() {
    let Some(o) = goal_reader("", "") else { return };
    o.clean();
    let all = o.pir("patina.data.all.0");
    assert!(all.contains(patina_ir::DATA_OFFER), "{all}");
    let reader = o.pir("Reader.use");
    for not in [patina_ir::DATA_DECODE, patina_ir::runtime::STR_EQ] {
        assert!(
            !reader.contains(not),
            "the call site calls `{not}`: {reader}"
        );
    }
    assert!(reader.contains(patina_ir::DATA_OFFER), "{reader}");
}

/// A mod that reads two kinds keeps neither (C06's one kind): its rows hold their
/// trait values as bytes, worked out at each call through the same function.
#[test]
fn a_kind_not_kept_holds_its_trait_values_as_bytes() {
    let Some(o) = goal_reader(
        "
pub data Note in \"notes/\"

pub struct Note {
    id: string
    text: string
}
",
        "        for n in data.all(Note) {\n            goals += 1\n        }\n",
    ) else {
        return;
    };
    o.clean();
    let all = o.pir("patina.data.all.0");
    assert!(!all.contains(patina_ir::DATA_OFFER), "{all}");
    assert!(o.pir("Reader.use").contains(patina_ir::DATA_OFFER));
}

/// A tag in a data file (item 657's report key, Q11): written by its key, as the
/// engine knows it (`ns:a.b`), its only identity (owner, 2026-11-22). The schema
/// declares the field `Key("manifold:tag")`, which the engine checks at load; the
/// compiler checks it names a tag the catalog has. Source's spelling,
/// `ns:tag/a/b`, is not a data file's: P0615, with the key as its fix.
#[test]
fn a_tag_in_data_is_written_by_its_engine_key() {
    const TAGGED: &str = "pub data Marker in \"markers/\"

pub struct Marker {
    id: string
    key: Tag
}
";
    let marker = |key: &str| format!("Marker(id: \"game:door\", key: \"{key}\")\n");
    let Some(o) = build_types(TAGGED, &[("markers/door.ron", &marker("base:opens_doors"))]) else {
        return;
    };
    o.clean();
    let linked = o.build.linked.as_ref().unwrap();
    let (_, schema) = linked
        .data_files
        .iter()
        .find(|(p, _)| p == "data/declarations/data_kinds.ron")
        .expect("the schema is written");
    assert!(
        schema.contains("(name: \"key\", ty: Key(\"manifold:tag\")),"),
        "{schema}"
    );
    // Source's spelling of it.
    let Some(o) = build_types(
        TAGGED,
        &[("markers/door.ron", &marker("base:tag/opens_doors"))],
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        (
            "P0615",
            "a data file names a tag by its key, `base:opens_doors`, not `base:tag/opens_doors`"
        )
    );
    // A tag the catalog lacks, named as data names it.
    let Some(o) = build_types(TAGGED, &[("markers/door.ron", &marker("base:opens_gates"))]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        ("P0615", "there is no tag `base:opens_gates`")
    );
}

// ---- ids made once from the title (Q7) ---------------------------------------------

/// Q7: a quest written without its `id` is P0613, whose fix writes one made from its
/// title. Once written, it is the file's: retitling the quest keeps it, and the
/// chapter checks.
#[test]
fn a_quest_without_an_id_is_given_one_made_from_its_title() {
    let Some(o) = build(&[(
        "quests/one.ron",
        &with("(title: \"Seeds of Change\", at: (x: 1, y: 0), tasks: []),"),
    )]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        said(&e),
        (
            7,
            "(",
            "P0613",
            "`Quest` needs `id`",
            "an id is made once, from the title, and kept when the title changes: progress is saved by it",
            "Add `id: \"seeds_of_change\"`"
        )
    );
    let fixed = o.fixed();
    assert!(
        fixed.contains("(id: \"seeds_of_change\", title: \"Seeds of Change\", at:"),
        "{fixed}"
    );
    // Retitled after: the id stays, and the chapter checks.
    let retitled = fixed.replace("\"Seeds of Change\"", "\"Seeds of Plenty\"");
    let Some(o) = build(&[("quests/one.ron", &retitled)]) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
    assert!(retitled.contains("id: \"seeds_of_change\""));
}

/// Q7: a made id is none of its list's others (`a` is taken, so a quest titled "A"
/// is `a_2`); an apostrophe goes and other marks separate words. A task or a reward,
/// which has no title, is named by its kind (`Collect` is `collect`, `CoinReward`
/// `coin_reward`), two of one kind apart. A chapter's own id is its key, in the mod's
/// namespace.
#[test]
fn a_made_id_is_none_of_its_siblings_and_a_task_is_named_by_its_kind() {
    let fixes = |text: &str| -> Vec<(String, String)> {
        let Some(o) = build(&[("quests/one.ron", text)]) else {
            return Vec::new();
        };
        o.build
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| {
                (
                    d.message.clone(),
                    d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
                )
            })
            .collect()
    };
    let got = fixes(&with(
        "(title: \"A\", at: (x: 1, y: 0), tasks: []),
        (title: \"Night's Watch!\", at: (x: 2, y: 0),
         tasks: [(kind: Collect(item: \"base:bread\")), (kind: Collect(item: \"base:bread\"))],
         rewards: [(kind: CoinReward(amount: 5))]),",
    ));
    if got.is_empty() && backend().is_none() {
        return;
    }
    let want = |m: &str, f: &str| (m.to_string(), f.to_string());
    assert_eq!(
        got,
        [
            want("`Quest` needs `id`", "Add `id: \"a_2\"`"),
            want("`Quest` needs `id`", "Add `id: \"nights_watch\"`"),
            want("`TaskEntry` needs `id`", "Add `id: \"collect\"`"),
            want("`TaskEntry` needs `id`", "Add `id: \"collect_2\"`"),
            want("`Reward` needs `id`", "Add `id: \"coin_reward\"`"),
        ]
    );
    let root = ONE
        .replace("    id: \"game:one\",\n", "")
        .replace("QUEST", "");
    let got = fixes(&root);
    assert_eq!(
        got,
        [want(
            "`Chapter` needs its `id`: `\"game:<name>\"`",
            "Add `id: \"game:one\"`"
        )]
    );
}

/// [Q6] A quest that can never open is refused at build. Every `ref` resolves (a missing
/// one is P0618), so a quest can never open only when it waits on a circle: on one itself
/// (one requiring itself included), or on a quest that does. The build stops at the
/// circle, and a chapter with none, however long its chains, builds: each of its quests
/// opens once those before it are done.
#[test]
fn a_quest_that_can_never_open_stops_the_build() {
    // Waits on itself.
    let own = "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires: [\"b\"]),";
    let Some(o) = build(&[("quests/one.ron", &with(own))]) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.message.as_str()), ("P0619", "b requires b."));
    // Waits on a circle it isn't part of: `e` needs `c`, which `c` and `d` hold in a
    // circle; the build is refused at the circle that keeps all three shut.
    let waits = "(id: \"c\", title: \"C\", at: (x: 1, y: 0), tasks: [], requires: [\"d\"]),
        (id: \"d\", title: \"D\", at: (x: 2, y: 0), tasks: [], requires: [\"c\"]),
        (id: \"e\", title: \"E\", at: (x: 3, y: 0), tasks: [], requires_any: [\"c\"]),";
    let Some(o) = build(&[("quests/one.ron", &with(waits))]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        ("P0619", "c requires d, which requires c.")
    );
    // No circle: a chain through `requires` and `requires_any`, across two chapters,
    // builds with nothing said.
    let chain = "(id: \"c\", title: \"C\", at: (x: 1, y: 0), tasks: [], requires: [\"a\"]),
        (id: \"d\", title: \"D\", at: (x: 2, y: 0), tasks: [], requires_any: [\"a\", \"c\"]),
        (id: \"e\", title: \"E\", at: (x: 3, y: 0), tasks: [], requires: [\"c\", \"game:two/z\"]),";
    let two = "Chapter(id: \"game:two\", title: \"Two\", icon: \"game:wheat\", quests: [
        (id: \"z\", title: \"Z\", at: (x: 0, y: 0), tasks: [], requires: [\"game:one/d\"]),
    ])";
    let Some(o) = build(&[("quests/one.ron", &with(chain)), ("quests/two.ron", two)]) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

/// [`TYPES`] with `requires_any` marked `any`: one of the quests it names is enough
/// [Q39; the owner's decision, 2026-12-05].
fn marked() -> String {
    TYPES.replace("    requires_any:", "    any requires_any:")
}

/// Q39: a circle with a way out builds once `requires_any` is marked `any`. `b` needs
/// `c` or `a`, and `c` needs `b`: `a` waits on nothing, so `b` opens after it and `c`
/// after `b`. Unmarked, the same chapter is refused at its circle, the check taking
/// `requires_any` as a hard edge.
#[test]
fn a_circle_with_a_way_out_through_an_any_field_builds() {
    let escape =
        "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires_any: [\"c\", \"a\"]),
        (id: \"c\", title: \"C\", at: (x: 2, y: 0), tasks: [], requires: [\"b\"]),";
    let Some(o) = build_types(&marked(), &[("quests/one.ron", &with(escape))]) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
    let Some(o) = build(&[("quests/one.ron", &with(escape))]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        ("P0619", "b requires_any c, which requires b.")
    );
    // A way out further off: `d` needs `e` or `f`, `e` needs `d`, and `f` needs `a`.
    let longer =
        "(id: \"d\", title: \"D\", at: (x: 1, y: 0), tasks: [], requires_any: [\"e\", \"f\"]),
        (id: \"e\", title: \"E\", at: (x: 2, y: 0), tasks: [], requires: [\"d\"]),
        (id: \"f\", title: \"F\", at: (x: 3, y: 0), tasks: [], requires: [\"a\"]),";
    let Some(o) = build_types(&marked(), &[("quests/one.ron", &with(longer))]) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

/// Q39: an `any` field whose every quest waits on the record is no way out. `b` needs
/// `c` or `d`, and both need `b`: the circle through the first is said, then the one
/// through the second, each once. A hard `requires` beside the `any` field still holds
/// alone: `g` needs `a` or `h`, and `h`, which needs `g`.
#[test]
fn a_circle_whose_any_field_has_no_way_out_is_refused() {
    let none_out =
        "(id: \"b\", title: \"B\", at: (x: 1, y: 0), tasks: [], requires_any: [\"c\", \"d\"]),
        (id: \"c\", title: \"C\", at: (x: 2, y: 0), tasks: [], requires: [\"b\"]),
        (id: \"d\", title: \"D\", at: (x: 3, y: 0), tasks: [], requires: [\"b\"]),";
    let Some(o) = build_types(&marked(), &[("quests/one.ron", &with(none_out))]) else {
        return;
    };
    let got: Vec<(&str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.code, e.message))
        .collect();
    assert_eq!(
        got,
        [
            ("P0619", "b requires_any c, which requires b.".to_string()),
            ("P0619", "d requires b, which requires_any d.".to_string()),
        ]
    );
    let hard = "(id: \"g\", title: \"G\", at: (x: 1, y: 0), tasks: [], requires: [\"h\"], requires_any: [\"a\", \"h\"]),
        (id: \"h\", title: \"H\", at: (x: 2, y: 0), tasks: [], requires: [\"g\"]),";
    let Some(o) = build_types(&marked(), &[("quests/one.ron", &with(hard))]) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        ("P0619", "g requires h, which requires g.")
    );
}

/// Q39: `any` marks a list of `ref`s; on any other field it is an error at the word.
#[test]
fn any_marks_only_a_list_of_refs() {
    for (field, name) in [
        ("any tags: [string] = []", "tags"),
        ("any count: int = 0", "count"),
    ] {
        let types = TYPES.replace(
            "    optional: bool = false\n",
            &format!("    optional: bool = false\n    {field}\n"),
        );
        let Some(o) = build_types(&types, &[]) else {
            return;
        };
        let e = o.only();
        assert_eq!(
            (e.code, e.token.as_str(), e.message.clone()),
            (
                "P0631",
                "any",
                format!("`any` marks a list of `ref`s, and `{name}` isn't one")
            )
        );
    }
}
