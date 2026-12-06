//! Rung 5, reloads that change fields, against Manifold's real host bundle: `was`
//! names reach the persist declarations, `upgrade(old)` checks against the shape
//! ledger and links as a function the engine calls, `on load` links into the task
//! system, and each mistake with these features, and each edit a running game can't
//! take live, gives its diagnostic: the line, the token, the message, the help and
//! the fix. Without an engine it fails
//! (`review_driver_support/engine.rs`).

use patina_manifold::ManifoldLinked;
use std::path::PathBuf;
use std::sync::Arc;

use patina_backend::ShapeLedger;
use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Diagnostic, Severity};
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

mod review_driver_support;
use review_driver_support::{assets, backend, base_closure, base_interfaces, without};

fn koth() -> String {
    std::fs::read_to_string(root().join("tests/mods/patina-koth/scripts/king_of_the_hill.pta"))
        .unwrap()
}

/// The test-only referee: a world component with no synced var.
fn referee() -> String {
    std::fs::read_to_string(root().join("tests/mods/patina-koth/scripts/referee.pta")).unwrap()
}

/// `db` on the base packs the minigame builds on: base-teams' Scoreboard and Sides,
/// base-logic's Zone, their data and `pub` surfaces (ladder-on-base 2).
fn on_base(db: &mut Db) {
    let base = base_closure(&["base-teams".to_string(), "base-logic".to_string()]);
    let names: Vec<&str> = base.iter().map(String::as_str).collect();
    db.set_assets(assets(&names));
    db.set_interfaces(base_interfaces(&base));
}

/// A session over the minigame: its database and its shape ledger, built once as the
/// minigame stands, on its committed ledger (its release). Each save here is
/// published: the ledger records it, as a release does (D09).
struct Watch {
    db: Db,
    ledger: ShapeLedger,
}

impl Watch {
    fn new(backend: &Arc<Backend>) -> Self {
        let released =
            std::fs::read_to_string(root().join("tests/mods/patina-koth/.patina/shapes.txt"))
                .unwrap();
        let mut w = Watch {
            db: Db::new(backend.clone()),
            ledger: ShapeLedger::parse(&released).unwrap(),
        };
        w.db.set_release(true);
        on_base(&mut w.db);
        w.db.set_file("scripts/referee.pta", referee());
        let b = w.save(&koth());
        assert!(
            b.linked.is_some() && b.diagnostics.is_empty(),
            "{:?}",
            b.diagnostics
        );
        w
    }

    fn save(&mut self, koth: &str) -> Build {
        self.db
            .set_file("scripts/king_of_the_hill.pta", koth.to_string());
        let b = self.db.build("patina-koth", &self.ledger);
        if let Some(linked) = &b.linked {
            self.ledger = b.ledger.clone();
            // Every component these tests build is a valid one, the ones with an
            // `upgrade` among them.
            wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
                .validate_all(&linked.component)
                .expect("the component validates");
        }
        b
    }

    fn save_referee(&mut self, text: &str) -> Build {
        self.db.set_file("scripts/referee.pta", text.to_string());
        let b = self.db.build("patina-koth", &self.ledger);
        if b.linked.is_some() {
            self.ledger = b.ledger.clone();
        }
        b
    }

    /// A diagnostic as (line, token, message, help, fix).
    fn seen(&self, d: &Diagnostic) -> (u32, String, String, String, String) {
        let text = self.db.file(&d.file).unwrap();
        let at = LineIndex::new(text).line_col(d.range.start);
        (
            at.line,
            text[d.range.start as usize..d.range.end as usize].to_string(),
            d.message.clone(),
            d.help.clone().unwrap_or_default(),
            d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
        )
    }
}

const UPGRADE: &str = "    upgrade(old) {
        if let t = old.time_left { time_left = round(t / 1s) }
    }

    on player_left(player: Player) {";

/// `time_left` in whole seconds.
fn whole_seconds(s: &str) -> String {
    s.replace(
        "    sync var time_left = 0s\n",
        "    sync var time_left = 0\n",
    )
    .replace(
        "time_left = round_length",
        "time_left = round(round_length / 1s)",
    )
    .replace("time_left -= 1s", "time_left -= 1")
}

#[test]
fn was_names_and_the_upgrade_reach_the_declarations() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::new(&backend);
    let renamed = koth().replace("time_left", "seconds_left").replace(
        "    sync var seconds_left = 0s",
        "    sync var seconds_left = 0s was time_left",
    );
    let b = w.save(&renamed);
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    assert!(
        w.ledger
            .text()
            .contains("king_of_the_hill--public 2 phase:Phase,seconds_left:time")
    );
    let linked = b.linked.unwrap();
    let decls = String::from_utf8_lossy(&linked.manifold().declarations).to_string();
    assert!(decls.contains("time_left"), "the old name is declared");

    // The type changes; the upgrade reads the old time by its old name.
    let mut w = Watch::new(&backend);
    let typed = whole_seconds(&koth()).replace("    on player_left(player: Player) {", UPGRADE);
    let b = w.save(&typed);
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    let linked = b.linked.unwrap();
    assert!(
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name == "patina.upgrade.KingOfTheHill"),
        "the upgrade's entry"
    );
    assert!(
        linked
            .pir
            .exports
            .iter()
            .any(|e| e.name.starts_with("manifold:ecs/plugin-calls")),
        "the engine reaches it through plugin-calls"
    );
    // Built again, the upgrade still reads the older copy's time.
    let b = w.save(&typed);
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
}

/// A setting's old names reach its settings part's persist declaration, as a var's
/// reach its part's, so a placed thing's saved value of it carries over [A1; the
/// owner's decision, 2026-12-05]; an old name a member still has, or one given twice
/// across a var and a setting, is refused.
#[test]
fn a_settings_was_names_reach_the_settings_parts_declaration() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::new(&backend);
    let renamed = koth().replace("points_to_win", "goal").replace(
        "    let goal = 100",
        "    let goal = 100 was points_to_win, win_at",
    );
    let b = w.save(&renamed);
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    let linked = b.linked.unwrap();
    let schemas = &backend.bundle.schemas;
    let decl = patina_host::value::decode(
        schemas,
        &schemas.payloads["mod-declarations"].shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode");
    let some = |v: &patina_host::Value| match v {
        patina_host::Value::Option(Some(inner)) => inner.as_ref().clone(),
        v => v.clone(),
    };
    let Some(patina_host::Value::List(server)) = decl.field("server") else {
        panic!("server")
    };
    let Some(patina_host::Value::List(parts)) = server[0].field("components") else {
        panic!("components")
    };
    let part = |id: &str| {
        parts
            .iter()
            .find(|p| p.field("local_id") == Some(&patina_host::Value::str(id)))
            .unwrap_or_else(|| panic!("no part `{id}`"))
    };
    let settings = part("king_of_the_hill--settings");
    let persist = some(settings.field("persist").expect("persist"));
    let Some(patina_host::Value::List(was)) = persist.field("was") else {
        panic!("was: {persist:?}")
    };
    assert_eq!(
        was,
        &vec![patina_host::Value::record([
            ("path", patina_host::Value::str("goal")),
            (
                "names",
                patina_host::Value::list([
                    patina_host::Value::str("points_to_win"),
                    patina_host::Value::str("win_at"),
                ]),
            ),
        ])]
    );
    // The base part's `was` stays the vars' own.
    let base = part("king_of_the_hill");
    let persist = some(base.field("persist").expect("persist"));
    assert_eq!(persist.field("was"), Some(&patina_host::Value::list([])));

    // A member's name now, and a name given twice: refused.
    let mut w = Watch::new(&backend);
    let b = w.save(&koth().replace(
        "    let points_to_win = 100",
        "    let points_to_win = 100 was round_length",
    ));
    let d = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(d.code, "P0961", "{d:?}");
    let b = w.save(&koth().replace(
        "    let points_to_win = 100",
        "    let points_to_win = 100 was target
    sync var aim = 0 was target",
    ));
    let d = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(d.code, "P0962", "{d:?}");
    assert_eq!(
        d.message,
        "`target` is already an old name of another member"
    );
}

#[test]
fn on_load_joins_the_task_system() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::new(&backend);
    let b = w.save(&koth().replace(
        "    on player_left(player: Player) {",
        "    on load {
        if phase != .waiting { rounds = start run_rounds() }
    }

    on player_left(player: Player) {",
    ));
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    let linked = b.linked.unwrap();
    assert!(
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name == "patina.dispatch.KingOfTheHill.load"),
        "a dispatch for `on load`"
    );
}

/// Each mistake an upgrade invites, with what the checker says.
#[test]
fn upgrade_mistakes_give_their_diagnostics() {
    let Some(backend) = backend() else { return };
    /// An edit, and what is said of it: line, token, message, help, fix.
    type Case = (
        &'static str,
        (u32, &'static str, &'static str, &'static str, &'static str),
    );
    let cases: [Case; 6] = [
        (
            "        if let t = old.time_lft { time_left = round(t / 1s) }",
            (
                28,
                "time_lft",
                "no earlier version of `KingOfTheHill` saved a var `time_lft`",
                "did you mean `old.time_left`?",
                "change it to `time_left`",
            ),
        ),
        (
            "        time_left = round(old.time_left / 1s)",
            (
                28,
                "old.time_left",
                "`old.time_left` might be missing: an older copy may not have it",
                "read it with `if let before = old.time_left { … }`, or say what to use when it's missing: `old.time_left ?? …`",
                "",
            ),
        ),
        (
            "        let o = old",
            (
                28,
                "old",
                "`old` is the older copy: read one of its vars, as in `old.time_left`",
                "an older copy is read one var at a time, and any of them may be missing",
                "",
            ),
        ),
        (
            "        world.tell(\"Upgraded\")",
            (
                28,
                "world.tell(\"Upgraded\")",
                "an upgrade can't call the host",
                "an upgrade runs once per saved copy, without the world: it reads `old` and the settings, computes, and sets this component's vars",
                "",
            ),
        ),
        // An enum's case can be set (versioning-2, the engine's E2); a paused call can't.
        (
            "        rounds = none",
            (
                28,
                "rounds = none",
                "an upgrade can't set `rounds`: it sets ints, floats, times, angles, bools, text and enum cases",
                "`rounds` keeps its saved value by name (or a `was` name), else starts at its starting value",
                "",
            ),
        ),
        (
            "        time_left = round(old.time_left ?? 0s)",
            (
                28,
                "old.time_left ?? 0s",
                "`round` takes a plain number, but this is a time",
                "make it plain first by dividing by its unit: `round(x / 1s)`",
                "",
            ),
        ),
    ];
    for (line, want) in cases {
        let mut w = Watch::new(&backend);
        let src = whole_seconds(&koth()).replace(
            "    on player_left(player: Player) {",
            &format!(
                "    upgrade(old) {{\n{line}\n    }}\n\n    on player_left(player: Player) {{"
            ),
        );
        let b = w.save(&src);
        let first = b
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .unwrap_or_else(|| panic!("{line}: no error"));
        let (l, token, message, help, fix) = w.seen(first);
        assert_eq!(
            (
                l,
                token.as_str(),
                message.as_str(),
                help.as_str(),
                fix.as_str()
            ),
            want,
            "{line}"
        );
        // Each fix that is offered gives a mod that builds.
        if let Some(f) = first.fixes.first() {
            let mut fixed = w.db.file(&first.file).unwrap().to_string();
            for e in f.edits.iter().rev() {
                fixed.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
            }
            let b = w.save(&fixed);
            assert!(b.linked.is_some(), "{line}, fixed: {:?}", b.diagnostics);
        }
    }
}

#[test]
fn a_was_name_must_be_free() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::new(&backend);
    let b = w.save(&koth().replace(
        "    sync var time_left = 0s\n",
        "    sync var time_left = 0s\n    sync var left = 0s was phase\n",
    ));
    let d = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(
        w.seen(d),
        (
            16,
            "phase".into(),
            "`phase` is still a member of `KingOfTheHill`, so it can't be an old name".into(),
            "`was` names what a var or a setting was called before; a member of that name now would take its saved value".into(),
            String::new()
        )
    );
}

/// What a save does to the running game, said at the line before it is written.
#[test]
fn edits_a_running_game_cant_take_live_are_reported() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::new(&backend);

    // Applies live: a new var, a rename with `was`, a type change with an upgrade.
    let b = w.save(&koth().replace(
        "    sync var time_left = 0s\n",
        "    sync var time_left = 0s\n    sync var round = 0\n",
    ));
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    let mut w = Watch::new(&backend);
    let b =
        w.save(&whole_seconds(&koth()).replace("    on player_left(player: Player) {", UPGRADE));
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);

    // A type change with no upgrade: every copy resets it.
    let mut w = Watch::new(&backend);
    let b = w.save(&whole_seconds(&koth()));
    let seen: Vec<_> = b.diagnostics.iter().map(|d| w.seen(d)).collect();
    assert_eq!(
        seen,
        [(
            15,
            "time_left".to_string(),
            "`time_left` was a time and is now an int: every copy starts it again at its starting value".to_string(),
            "to carry the value over, add `upgrade(old) { if let before = old.time_left { time_left = … } }`".to_string(),
            String::new()
        )]
    );
    assert!(
        b.diagnostics
            .iter()
            .all(|d| d.code == "P0971" && !d.is_error())
    );

    // A var that changes who sees it.
    let mut w = Watch::new(&backend);
    let b = w.save(&koth().replace("    sync var time_left = 0s\n", "    var time_left = 0s\n"));
    let seen: Vec<_> = b
        .diagnostics
        .iter()
        .map(|d| (w.seen(d).0, d.code))
        .collect();
    assert_eq!(seen, [(15, "P0971")], "{:?}", b.diagnostics);

    // A var removed: its values go.
    let mut w = Watch::new(&backend);
    let dropped = koth()
        .replace("    var rounds: Task? = none     // the rounds while they run, so they can be stopped\n", "")
        .replace("            .waiting   => if world.players.count >= min_players { rounds = start run_rounds() }", "            .waiting   => if world.players.count >= min_players { start run_rounds() }")
        .replace("            rounds?.cancel()\n", "");
    let b = w.save(&dropped);
    let msgs: Vec<_> = b
        .diagnostics
        .iter()
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert_eq!(
        msgs,
        [(
            "P0972",
            "every copy of `KingOfTheHill` loses `rounds`: no var has its name any more"
                .to_string()
        )]
    );

    // A first synced var on the referee adds a part: an engine whose development
    // reload adds components takes it live...
    let balanced = referee().replace(
        "component Referee {\n",
        "component Referee {\n    sync var balanced = 0\n",
    );
    if backend
        .bundle
        .description
        .features
        .get("reload_adds_components")
        == Some(&true)
    {
        let b = Watch::new(&backend).save_referee(&balanced);
        assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    }
    // ...and an older one needs a restart.
    let older = without(&["reload_adds_components"]).expect("an engine");
    let mut w = Watch::new(&older);
    let b = w.save_referee(&balanced);
    let d = &b.diagnostics[0];
    assert_eq!(b.diagnostics.len(), 1, "{:?}", b.diagnostics);
    assert_eq!(d.code, "P0970");
    assert_eq!(
        w.seen(d),
        (
            6,
            "balanced".into(),
            "this edit needs a restart: `balanced` is `Referee`'s first var for this audience, which adds a part (`referee--public`) to the component".into(),
            "the running game keeps the code it has until it restarts; the edit is saved and applies then".into(),
            String::new()
        )
    );
    assert!(
        b.linked.is_some(),
        "it builds: the game takes it at its next start"
    );

    // A fresh session with no build in memory compares with the ledger.
    let mut fresh = Watch {
        db: Db::new(backend.clone()),
        ledger: w.ledger.clone(),
    };
    on_base(&mut fresh.db);
    fresh.db.set_file("scripts/referee.pta", referee());
    let b = fresh.save(&whole_seconds(&koth()));
    assert!(
        b.diagnostics.iter().any(|d| d.code == "P0971"),
        "{:?}",
        b.diagnostics
    );
}
