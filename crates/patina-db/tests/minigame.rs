//! Rung 4, the round-based minigame (`examples/scripts/03-minigame`, king of the
//! hill), through every stage against Manifold's real host bundle: the script checks
//! and links on the base library (base-teams' Scoreboard and Sides, base-logic's
//! Zone: their data and `pub` surfaces, as a build sees its dependencies), its
//! functions that wait become resumable with their wait sites declared, and each
//! deliberate mistake, put in place of the script, gives its designed diagnostic:
//! the line, the token, the message, the help and the quick fix. Fails without an
//! engine.

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use patina_sema::Severity;
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

mod review_driver_support;
use review_driver_support::{assets, backend, base_closure, base_interfaces};

fn example(file: &str) -> String {
    std::fs::read_to_string(root().join("examples/scripts/03-minigame").join(file)).unwrap()
}

/// A database over `koth` on the base packs it names (ladder-on-base 2).
fn db(backend: &Arc<Backend>, koth: &str) -> Db {
    let base = base_closure(&["base-teams".to_string(), "base-logic".to_string()]);
    let names: Vec<&str> = base.iter().map(String::as_str).collect();
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets(&names));
    db.set_interfaces(base_interfaces(&base));
    db.set_file("scripts/king_of_the_hill.pta", koth.to_string());
    db
}

/// A field of a flat JSON object: a string or a number.
fn field(json: &str, key: &str) -> String {
    let start = json.find(&format!("\"{key}\"")).expect(key);
    let rest = &json[start + key.len() + 2..];
    let rest = rest[rest.find(':').unwrap() + 1..].trim_start();
    match rest.strip_prefix('"') {
        Some(s) => {
            let mut out = String::new();
            let mut chars = s.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => out.extend(chars.next()),
                    '"' => break,
                    c => out.push(c),
                }
            }
            out
        }
        None => rest
            .split([',', '\n', '}'])
            .next()
            .unwrap()
            .trim()
            .to_string(),
    }
}

#[test]
fn the_minigame_checks_and_links_with_its_waits() {
    let Some(backend) = backend() else { return };
    let mut db = db(&backend, &example("king_of_the_hill.pta"));
    let build = db.build("koth", &Default::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity != Severity::Warning)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = build.linked.expect("a component");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("a valid component");
    for name in [
        "KingOfTheHill.run_rounds",
        "KingOfTheHill.count_down",
        "KingOfTheHill.play_round",
        "KingOfTheHill.show_results",
        "patina.sys.tasks",
        "patina.sys.world",
        "patina.task.spawn",
        "patina.task.next_frame",
    ] {
        assert!(linked.pir.function(name).is_some(), "{name} missing");
    }
    // A function that waits takes a mode last and gives a status first.
    let f = linked.pir.function("KingOfTheHill.count_down").unwrap();
    assert_eq!(f.params.len(), 4, "the frame table, the entity, the mode");
    assert_eq!(f.results, vec![patina_ir::ValTy::I32]);
}

/// Wait sites are named by what they say, so an edit to other lines keeps every
/// site's id and layout; a new local kept across a wait changes that wait's layout
/// only [M4].
#[test]
fn wait_sites_keep_their_ids_across_edits_elsewhere() {
    let Some(backend) = backend() else { return };
    let src = example("king_of_the_hill.pta");
    // The functions' sites in full, through the PIR's lowered bodies.
    let lowered = |text: &str| {
        let mut db = db(&backend, text);
        let build = db.build("koth", &Default::default());
        build.linked.expect("it links").pir
    };
    let a = lowered(&src);
    // An edit elsewhere that moves every later line (a comment line above the
    // component, and a line added inside a function): sites numbered by where they
    // stand would all change; sites named by what they say keep their ids.
    let edited = src
        .replace(
            "component KingOfTheHill {",
            "// moved down a line
component KingOfTheHill {",
        )
        .replace(
            "        world.tell(\"Take the hill!\", as: .title)
",
            "        world.tell(\"Take the hill!\", as: .title)
        world.tell(\"Hold it.\")
",
        );
    assert_eq!(edited.lines().count(), src.lines().count() + 2);
    let b = lowered(&edited);
    let fid = |m: &patina_ir::Module, f: &str| {
        let body = patina_ir::print::function(m.function(f).unwrap());
        body.lines()
            .filter(|l| l.contains("push_frame"))
            // A frame's function, site and layout: its first three arguments (the
            // rest are where this build keeps the values, which any edit to the
            // function may move).
            .map(|l| {
                let args = l.split("push_frame(").nth(1).expect("its arguments");
                args.split(", ").take(3).collect::<Vec<_>>().join(", ")
            })
            .collect::<Vec<_>>()
    };
    for f in [
        "KingOfTheHill.count_down",
        "KingOfTheHill.play_round",
        "KingOfTheHill.show_results",
        "KingOfTheHill.run_rounds",
    ] {
        assert_eq!(
            fid(&a, f),
            fid(&b, f),
            "{f}: an edit elsewhere keeps its frames"
        );
    }
    // A wait that says something new, added above `wait 7s`: `count_down` gains a
    // site, and every site it had keeps its frame line (slice 4's decision 1).
    let longer = src.replace(
        "        wait 7s
",
        "        wait 2s
        wait 7s
",
    );
    assert_ne!(longer, src);
    let d = lowered(&longer);
    let (had, has) = (
        fid(&a, "KingOfTheHill.count_down"),
        fid(&d, "KingOfTheHill.count_down"),
    );
    assert_eq!(has.len(), had.len() + 1, "one more site: {has:#?}");
    for frame in &had {
        assert!(
            has.contains(frame),
            "a new wait keeps the others' sites: {frame} is not in {has:#?}"
        );
    }
    for f in [
        "KingOfTheHill.play_round",
        "KingOfTheHill.show_results",
        "KingOfTheHill.run_rounds",
    ] {
        assert_eq!(fid(&a, f), fid(&d, f), "{f} is untouched");
    }
    // A local live across `wait 1s` changes play_round's layout there, nothing else.
    let reshaped = src
        .replace(
            "        while time_left > 0 {",
            "        let bonus = 1\n        while time_left > 0 {",
        )
        .replace("score.award(1, to: team)", "score.award(bonus, to: team)");
    let c = lowered(&reshaped);
    assert_ne!(
        fid(&a, "KingOfTheHill.play_round"),
        fid(&c, "KingOfTheHill.play_round"),
        "the wait keeps `bonus` now"
    );
    for f in [
        "KingOfTheHill.count_down",
        "KingOfTheHill.show_results",
        "KingOfTheHill.run_rounds",
    ] {
        assert_eq!(fid(&a, f), fid(&c, f), "{f} is untouched");
    }
}

#[test]
fn each_mistake_gives_its_designed_diagnostic() {
    let Some(backend) = backend() else { return };
    let mistakes = root().join("examples/scripts/03-minigame/mistakes");
    let mut names: Vec<String> = std::fs::read_dir(&mistakes)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".pta"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 3);
    for name in names {
        let src = std::fs::read_to_string(mistakes.join(&name)).unwrap();
        let expect =
            std::fs::read_to_string(mistakes.join(name.replace(".pta", ".expect.json"))).unwrap();
        let mut first = db(&backend, &src);
        let build = first.build("koth", &Default::default());
        assert!(build.linked.is_none(), "{name} built");
        let d = build
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .unwrap_or_else(|| panic!("{name}: no error"));
        assert_eq!(d.file, "scripts/king_of_the_hill.pta", "{name}");
        let at = LineIndex::new(&src).line_col(d.range.start);
        let token = &src[d.range.start as usize..d.range.end as usize];
        let fix = d.fixes.first().map(|f| f.title.as_str());
        eprintln!(
            "{name}: {}:{} `{token}` {} | {} | {:?}",
            at.line,
            at.col,
            d.message,
            d.help.as_deref().unwrap_or(""),
            fix
        );
        assert_eq!(at.line.to_string(), field(&expect, "line"), "{name}: line");
        assert_eq!(token, field(&expect, "token"), "{name}: token");
        assert_eq!(d.message, field(&expect, "message"), "{name}: message");
        assert_eq!(
            d.help.clone().unwrap_or_default(),
            field(&expect, "help"),
            "{name}: help"
        );
        assert_eq!(fix, Some(field(&expect, "fix").as_str()), "{name}: fix");
        // Applying the fix gives a mod that builds.
        let f = &d.fixes[0];
        let mut fixed = src.clone();
        for e in f.edits.iter().rev() {
            fixed.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
        }
        let mut again = db(&backend, &fixed);
        let build = again.build("koth", &Default::default());
        assert!(
            build.linked.is_some(),
            "{name}: the fixed mod builds: {:#?}",
            build
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .collect::<Vec<_>>()
        );
    }
}

/// The checker's limits on where a wait stands [M2, A2, H5].
#[test]
fn waits_stand_where_they_can() {
    let Some(backend) = backend() else { return };
    // A handler may wait: it runs as a task its event starts (rung 6).
    let mut db = Db::new(Arc::clone(&backend));
    db.set_file(
        "scripts/w.pta",
        "component W {\n    on use(player: Player) {\n        wait 1s\n    }\n}\n".to_string(),
    );
    let build = db.build("w", &Default::default());
    assert!(build.linked.is_some(), "{:#?}", build.diagnostics);
    let cases = [
        (
            "component W {\n    fn f() -> int fails AmountError {\n        wait 1s\n        return 1\n    }\n}\n",
            "P0807",
        ),
        (
            "component W {\n    fn f() {\n        defer {\n            wait 1s\n        }\n    }\n}\n",
            "P0805",
        ),
        (
            "component W {\n    var t: Task? = none\n    fn f() {\n        let x = 1\n    }\n    on use(player: Player) {\n        t = start f()\n    }\n}\n",
            "P0813",
        ),
    ];
    for (src, code) in cases {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_file("scripts/w.pta", src.to_string());
        let build = db.build("w", &Default::default());
        assert!(
            build.diagnostics.iter().any(|d| d.code == code),
            "{code}: {:#?}",
            build.diagnostics
        );
    }
}

/// `nowait.pta`, the countdown without `wait`, is an excerpt of the minigame's own
/// component: laid over the minigame (its functions in place of `count_down`), it
/// gives the error that teaches M2 at each `after`, and nothing else.
#[test]
fn the_countdown_without_wait_is_taught_at_after() {
    let Some(backend) = backend() else { return };
    let nowait = example("compare/nowait.pta");
    let from = nowait.find("    fn count_down() {").expect("count_down");
    let to = nowait.rfind("\n}").expect("the component's end");
    let koth = example("king_of_the_hill.pta");
    let a = koth.find("    fn count_down() {").expect("count_down");
    let b = koth.find("    fn play_round() {").expect("play_round");
    let src = format!("{}{}\n\n{}", &koth[..a], &nowait[from..to], &koth[b..]);
    let mut db = db(&backend, &src);
    let build = db.build("koth", &Default::default());
    assert!(build.linked.is_none(), "it built");
    let ix = LineIndex::new(&src);
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| {
            (
                ix.line_col(d.range.start).line,
                d.code,
                &src[d.range.start as usize..d.range.end as usize],
                d.help.as_deref().unwrap_or(""),
            )
        })
        .collect();
    let line = |text: &str| ix.line_col(src.find(text).unwrap() as u32).line;
    let help = |d: &str| {
        format!(
            "write `wait {d}` and the steps after it, in one function; `start` that function to run it alongside"
        )
    };
    assert_eq!(
        errors,
        [
            (line("after(7s"), "P0861", "after", help("7s").as_str()),
            (
                line("after(1s, then: say_two"),
                "P0861",
                "after",
                help("1s").as_str()
            ),
            (
                line("after(1s, then: say_one"),
                "P0861",
                "after",
                help("1s").as_str()
            ),
            (
                line("after(1s, then: play_round"),
                "P0861",
                "after",
                help("1s").as_str()
            ),
        ]
    );
    let first = build
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
        .unwrap();
    assert_eq!(
        first.message,
        "Patina doesn't schedule calls: code waits where it stands"
    );
}

/// BK1 (a review_backend_link test, here because koth builds on base packs through
/// the driver support): the glue pushed the same helper twice (a mod with a world
/// system and an entity system got every skip function twice), and `assemble` let
/// the second of a name win. Every function of a linked module has its own name.
#[test]
fn bk1_a_linked_module_names_each_function_once() {
    let Some(backend) = backend() else { return };
    // King of the hill has a world system, an entity system and a task system. It
    // builds on the base packs its `mod.toml` names (ladder-on-base 2).
    let mut s = review_driver_support::session_of(&backend, "patina-koth");
    let build = s.save(&review_driver_support::scripts("patina-koth"));
    let errors: Vec<_> = build.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "no error wanted: {errors:#?}");
    let linked = build.linked.expect("it links");
    let mut seen: std::collections::BTreeMap<&str, usize> = Default::default();
    for f in &linked.pir.functions {
        *seen.entry(f.name.as_str()).or_default() += 1;
    }
    let twice: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).collect();
    assert!(twice.is_empty(), "defined more than once: {twice:?}");
    // Both systems are there. (Since rung 13 neither walks a whole `HostEvent`:
    // each reads only the kinds it declares, so no skip function is shared.)
    assert!(seen.contains_key("patina.sys.world") && seen.contains_key("patina.sys.entity"));
}
