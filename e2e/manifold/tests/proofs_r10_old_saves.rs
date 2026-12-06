//! A save made before R9-4 loads after it (round 10's integration). Before R9-4 a
//! synced optional whose none is a value its type never takes (`Task?`, a placed
//! thing's `Team?` and `Marker?`, a handle's `WorldSpace?`) was saved as its value
//! alone, the engine's `I64`, none being 0. Since R9-4 the part a screen reads
//! declares it as the engine's `Option(I64)`, the next version of the part, and the
//! engine carries a saved copy into it by its own rule (a value becomes `Some` of
//! it), so a saved none would be "some 0", which a screen reads as 0. The compiler
//! gives such a part's component an upgrade that answers a saved 0 with `None`, from
//! its shape ledger (a release that saved the field by its value); the engine takes an
//! optional from an upgrade's answer. These tests save a world under the old
//! encoding, load it under the new one, and read each optional three ways: the
//! part's bytes on the server before any code runs, a player's screen (`Ne`, `Lt`,
//! `Present`, as `proofs_r10_lang_screens.rs` reads them), and the mod's own code
//! (`== none`). A saved none stays none and a saved value stays that value.
//!
//! A development session's records are saved under drafts, which the engine migrates
//! by name only, with no upgrade (final list D09's E1): there a saved none is carried
//! as "some 0" until the part is next written. The mod's code reads it as none
//! throughout, and the part's next write sends `None`.
//!
//! The old encoding is written by this compiler: a `sync var task: int` is saved as
//! the `Task?` of a compiler before R9-4 was (an `I64`, by its value, 0 for none: the
//! same bytes and the same engine schema), so the engine carries exactly what it
//! would carry from such a save.
//!
//! - `a_released_save_from_before_r9_4_keeps_none_as_none`
//! - `a_released_save_from_before_r9_4_keeps_a_value_as_the_value`
//! - `a_development_save_from_before_r9_4_reads_none_and_is_none_once_written`

mod support;

use std::path::{Path, PathBuf};

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_ui_runtime::ScreenPart;
use support::{Session, player_pack, write};

const MOD: &str = "patina-r10-old-save";
const PACK: &str = "patina-e2e-r10-old-save";
const KEEPER: &str = "patina-r10-old-save:keeper";
const KEEPER_PUBLIC: &str = "patina-r10-old-save:keeper--public";
const DT: f32 = 1.0 / 60.0;

/// The old encoding's stand-in: each optional an `int`, holding `task` and `space`
/// (0 for none, as the old encoding wrote none).
fn old_keeper(task: i64, space: i64) -> String {
    format!(
        "component Keeper {{
    sync var level = 5
    sync var task: int = {task}
    sync var team: int = 0
    sync var marker: int = 0
    sync var space: int = {space}
}}
"
    )
}

/// The keeper as R9-4 builds it. `seen` is what the mod's code reads when a player
/// joins: 1 when the task is none, 2 the team, 4 the marker, 8 the space; 16 that
/// it ran. It writes nothing a screen reads.
const NEW_KEEPER: &str = "component Keeper {
    sync var level = 5
    sync var task: Task? = none
    sync var team: Team? = none
    sync var marker: Marker? = none
    sync var space: WorldSpace? = none
    var seen = 0

    on player_joined(player: Player) {
        var s = 16
        if task == none { s += 1 }
        if team == none { s += 2 }
        if marker == none { s += 4 }
        if space == none { s += 8 }
        seen = s
    }
}
";

/// [`NEW_KEEPER`], which writes `level` too when a player joins, so its synced part
/// is sent again.
fn new_keeper_writing() -> String {
    NEW_KEEPER.replace(
        "        seen = s\n",
        "        seen = s\n        level = 6\n",
    )
}

/// A label for each optional's comparison and presence, as `keeper.ui.ron` of
/// `tests/mods/patina-r10-lang` has, about the world that carries the keeper.
fn screen() -> String {
    let mut labels = String::from(
        "        Label(text: Literal(\"level ne\"), visible_when: Some(Ne(left: \"world/patina-r10-old-save:keeper.level\", right: Literal(F32(100.0))))),\n",
    );
    for v in ["task", "team", "marker", "space"] {
        let at = format!("world/patina-r10-old-save:keeper.{v}");
        labels.push_str(&format!(
            "        Label(text: Literal(\"{v} ne\"), visible_when: Some(Ne(left: \"{at}\", right: Literal(F32(100.0))))),\n\
             \x20       Label(text: Literal(\"{v} lt\"), visible_when: Some(Lt(left: \"{at}\", right: Literal(F32(100.0))))),\n\
             \x20       Label(text: Literal(\"{v} present\"), visible_when: Some(Present(\"{at}\"))),\n"
        ));
    }
    format!(
        "UiDocument(format_version: 1, root: Screen(
    title: Literal(\"Keeper\"),
    subject: World,
    modal: false,
    root: VBox(spacing: 4.0, align: Stretch, children: [
{labels}    ]),
))
"
    )
}

/// The mod's folder in `tmp`, its keeper written by `keeper`.
fn folder(tmp: &Path, keeper: &str) -> PathBuf {
    let dir = tmp.join(MOD);
    write(
        &dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{MOD}\"
name = \"{MOD}\"
display_name = \"Patina R10 old save\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"patina_r10_old_save.component.wasm\"
data_format = 1

[assets]
dir = \"assets\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &dir,
        "data/scope_components/world.ron",
        &format!(
            "ScopeComponents(id: \"{MOD}:world\", scope: World, components: [\"{KEEPER}\"])\n"
        ),
    );
    write(&dir, "assets/ui/screens/keeper.ui.ron", &screen());
    write(&dir, "scripts/keeper.pta", keeper);
    dir
}

fn boot(dir: &Path, tmp: &Path, saves: &Path) -> Server {
    let pack = tmp.join(PACK);
    if !pack.exists() {
        player_pack(&pack, PACK, &[], true);
    }
    ModTest::at(dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot")
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(saves)
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

/// The entity that carries the keeper (the world's carrier).
fn carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(KEEPER_PUBLIC);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .find(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| Entity(e).to_bits())
        })
        .unwrap()
        .expect("the world carries the keeper")
}

/// The keeper's synced part: `level` and the four optionals, each the old encoding's
/// value or (`tagged`) the engine's `Option`, `None` for none.
fn public(server: &mut Server, at: u64, tagged: bool) -> (i64, Vec<Option<i64>>) {
    let b = support::part(server, at, KEEPER_PUBLIC);
    let mut i = 0;
    let level = support::int_at(&b, &mut i);
    let mut vals = Vec::new();
    for _ in 0..4 {
        if tagged {
            let tag = b[i];
            i += 1;
            assert!(tag <= 1, "an Option's tag: {b:?}");
            vals.push((tag == 1).then(|| support::int_at(&b, &mut i)));
        } else {
            vals.push(Some(support::int_at(&b, &mut i)));
        }
    }
    assert_eq!(i, b.len(), "the whole part: {b:?}");
    (level, vals)
}

/// Save a world under the old encoding holding `task` and `space`, then load it
/// under R9-4 (`release`: each a release, else a development session's drafts).
/// Gives the server, a player on it, and the keeper's carrier.
fn saved_then_loaded(task: i64, space: i64, release: bool, keeper: &str) -> Loaded {
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    let dir = folder(tmp.path(), &old_keeper(task, space));
    let mut session = Session::open(&dir, &[]);
    let built = if release {
        session.release()
    } else {
        session.build()
    };
    built.unwrap_or_else(|e| panic!("the old keeper compiles: {e:#?}"));
    let mut server = boot(&dir, tmp.path(), &saves);
    server.step(5).unwrap();
    let at = carrier(&mut server);
    assert_eq!(
        public(&mut server, at, false),
        (5, vec![Some(task), Some(0), Some(0), Some(space)]),
        "saved by the value alone, none as 0"
    );
    server.shutdown().expect("a clean shutdown saves the world");

    let saved = session
        .save("keeper.pta", keeper)
        .unwrap_or_else(|e| panic!("the keeper compiles under R9-4: {e:#?}"));
    eprintln!("the build's warnings: {:?}", saved.warnings);
    if release {
        session
            .release()
            .unwrap_or_else(|e| panic!("the next release: {e:#?}"));
    }
    let mut server = boot(&dir, tmp.path(), &saves);
    server.step(2).unwrap();
    let at = carrier(&mut server);
    let carried = public(&mut server, at, true);
    let mut viewer = server
        .join_viewer("Viewer", ViewerOptions { player_model: None })
        .expect("a player joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 60)
        .unwrap();
    let mut l = Loaded {
        server,
        viewer,
        at,
        carried,
        _session: session,
        _tmp: tmp,
    };
    l.step(4);
    l
}

struct Loaded {
    server: Server,
    viewer: Viewer,
    at: u64,
    /// The keeper's synced part as the engine carried it, before any code ran.
    carried: (i64, Vec<Option<i64>>),
    _session: Session,
    _tmp: tempfile::TempDir,
}

impl Loaded {
    fn step(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [], &mut [&mut self.viewer], 1)
                .unwrap();
            self.viewer.frame(DT);
        }
    }

    /// The labels the keeper's screen, about the world, shows on the player's machine.
    fn shown(&mut self) -> Vec<String> {
        manifold_client_state::screens::open_local(
            self.viewer.world(),
            &format!("{MOD}:keeper"),
            manifold_ui_protocol::ScreenSubjectWire::World,
        )
        .expect("the screen opens on the player's machine");
        self.step(4);
        self.viewer
            .screen_parts(&format!("{MOD}:keeper"))
            .into_iter()
            .filter_map(|p| match p {
                ScreenPart::Label(t) => Some(t.to_string()),
                _ => None,
            })
            .collect()
    }

    /// What the mod's code read when the player joined (`seen`).
    fn seen(&mut self) -> i64 {
        support::first_int(&mut self.server, self.at, KEEPER)
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

/// The labels shown for the optionals named in `there`, which must be their
/// comparisons with 100 and their presence; the others show nothing.
fn assert_shown(shown: &[String], there: &[&str]) {
    assert!(shown.iter().any(|l| l == "level ne"), "read: {shown:?}");
    let mut want: Vec<String> = Vec::new();
    for v in there {
        want.push(format!("{v} ne"));
        want.push(format!("{v} lt"));
        want.push(format!("{v} present"));
    }
    let mut got: Vec<String> = shown.iter().filter(|l| *l != "level ne").cloned().collect();
    got.sort();
    want.sort();
    assert_eq!(got, want, "{shown:?}");
}

/// [R9-4; round 10's integration] A release's save holding none in each optional,
/// made before R9-4, loads under the next release with none in each: the part holds
/// `None` before any code runs, a screen reads nothing, and the mod's code reads none.
#[test]
fn a_released_save_from_before_r9_4_keeps_none_as_none() {
    let mut l = saved_then_loaded(0, 0, true, NEW_KEEPER);
    assert_eq!(
        l.carried,
        (5, vec![None, None, None, None]),
        "none carried as none"
    );
    let shown = l.shown();
    assert_shown(&shown, &[]);
    assert_eq!(l.seen(), 16 + 1 + 2 + 4 + 8, "the code reads none in each");
    l.no_problems();
    l.server.shutdown().unwrap();
}

/// [R9-4; round 10's integration] A release's save holding a task and a space, made
/// before R9-4, loads with each as its value: present on the screen, unlike 100, and
/// not none in the code; the team and the marker stay none.
#[test]
fn a_released_save_from_before_r9_4_keeps_a_value_as_the_value() {
    let mut l = saved_then_loaded(7, 3, true, NEW_KEEPER);
    assert_eq!(
        l.carried,
        (5, vec![Some(7), None, None, Some(3)]),
        "a value carried as itself, none as none"
    );
    let shown = l.shown();
    assert_shown(&shown, &["task", "space"]);
    assert_eq!(
        l.seen(),
        16 + 2 + 4,
        "the code reads the task and the space"
    );
    l.no_problems();
    l.server.shutdown().unwrap();
}

/// [R9-4; round 10's integration; D09's E1] A development session's save from before
/// R9-4 (a task, no space): its drafts migrate by name only, so the engine carries
/// each saved value as `Some` of it, 0 too; the mod's code reads a saved 0 as none,
/// and once it writes the part (`level`) the screen reads none as nothing and the
/// task as its value.
#[test]
fn a_development_save_from_before_r9_4_reads_none_and_is_none_once_written() {
    let mut l = saved_then_loaded(7, 0, false, &new_keeper_writing());
    assert_eq!(
        l.carried,
        (5, vec![Some(7), Some(0), Some(0), Some(0)]),
        "a draft migrates by name only"
    );
    assert_eq!(l.seen(), 16 + 2 + 4 + 8, "the code reads a saved 0 as none");
    let at = l.at;
    assert_eq!(
        public(&mut l.server, at, true),
        (6, vec![Some(7), None, None, None]),
        "written again: none is None"
    );
    let shown = l.shown();
    assert_shown(&shown, &["task"]);
    l.no_problems();
    l.server.shutdown().unwrap();
}
