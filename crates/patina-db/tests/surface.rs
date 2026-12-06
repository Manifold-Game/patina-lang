//! What one mod sees of another and how it names it: `import` and `import … as`
//! [D6, X1], a name two dependencies share [X1], the mod's own names winning [Q7],
//! and the `pub` surface: `pub let`, `pub var`, `pub block` [X4, X5, C3]. Built
//! against Manifold's real host bundle; without an engine each test returns early
//! (`review_driver_support/engine.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic, Interface};
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::backend;

fn assets() -> Assets {
    let text = std::fs::read_to_string(root().join("examples/assets.txt")).unwrap();
    let mut a = Assets::parse(&text);
    patina_manifold::assets::finish(&mut a);
    a
}

/// A mod of its own: its scripts, and the surfaces of what it depends on.
fn a_mod(backend: &Arc<Backend>, files: &[(&str, &str)], deps: &[Interface]) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    db.set_verify(true);
    db.set_assets(assets());
    for (path, text) in files {
        db.set_file(path, text.to_string());
    }
    db.set_interfaces(deps.to_vec());
    db
}

/// The surface of mod `name`, built from one script.
fn surface(backend: &Arc<Backend>, name: &str, src: &str) -> Interface {
    let mut db = a_mod(backend, &[("scripts/a.pta", src)], &[]);
    clean(&db.build(name, &Default::default()));
    db.interface(name)
}

/// The surface of `beltworks`: a `pub` component with a `pub let`, a setting
/// that isn't `pub`, a `pub var` and a `pub fn`.
fn beltworks(backend: &Arc<Backend>) -> Interface {
    surface(
        backend,
        "beltworks",
        "pub component Conveyor {
    pub let speed = 2
    let secret = 1
    pub var load = 0
    pub fn slow() { load = 0 }
}
",
    )
}

/// The surface of `minecarts`, which also has a component `Conveyor`.
fn minecarts(backend: &Arc<Backend>) -> Interface {
    surface(
        backend,
        "minecarts",
        "pub component Conveyor {
    pub var carts = 0
    pub fn slow() { carts = 0 }
}
",
    )
}

/// A diagnostic as (line, token).
fn at(db: &Db, d: &Diagnostic) -> (u32, String) {
    let text = db.file(&d.file).unwrap_or("");
    let lc = LineIndex::new(text).line_col(d.range.start);
    (
        lc.line,
        text.get(d.range.start as usize..d.range.end as usize)
            .unwrap_or("")
            .to_string(),
    )
}

fn errors(b: &Build) -> Vec<&Diagnostic> {
    b.diagnostics.iter().filter(|d| d.is_error()).collect()
}

/// A build's errors as (code, line, token, message).
fn said(db: &Db, b: &Build) -> Vec<(&'static str, u32, String, String)> {
    errors(b)
        .iter()
        .map(|e| {
            let (line, token) = at(db, e);
            (e.code, line, token, e.message.clone())
        })
        .collect()
}

fn clean(b: &Build) {
    assert!(errors(b).is_empty(), "no error wanted: {:#?}", errors(b));
    assert!(b.linked.is_some(), "it links");
}

fn e(
    code: &'static str,
    line: u32,
    token: &str,
    message: &str,
) -> (&'static str, u32, String, String) {
    (code, line, token.to_string(), message.to_string())
}

// ---- import -------------------------------------------------------------------------

/// `import beltworks.Conveyor` names the dependency's component bare in its file;
/// `as Belt` names it so instead, in queries, `needs` and members alike [D6, X1].
#[test]
fn an_import_names_a_dependencys_component_in_its_file() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend), minecarts(&backend)];
    let plain = "import beltworks.Conveyor

component Chill {
    needs belt: Conveyor
    sync var n = 0
    on use(player: Player) {
        belt.slow()
        n = world.count(Conveyor)
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/chill.pta", plain)], &deps);
    clean(&db.build("frostcraft", &Default::default()));

    let renamed = "import beltworks.Conveyor as Belt

component Freeze {
    sync var n = 0
    on use(player: Player) {
        for belt in world.all(Belt) {
            belt.Belt.slow()
            n += belt.Belt.load
        }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/freeze.pta", renamed)], &deps);
    clean(&db.build("frostcraft", &Default::default()));
}

/// An import holds in its own file only.
#[test]
fn an_import_holds_in_its_own_file() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend), minecarts(&backend)];
    let one = "import beltworks.Conveyor as Belt\ncomponent A {\n    needs belt: Belt\n}\n";
    let two = "component B {\n    needs belt: Belt\n}\n";
    let mut db = a_mod(
        &backend,
        &[("scripts/a.pta", one), ("scripts/b.pta", two)],
        &deps,
    );
    let b = db.build("frostcraft", &Default::default());
    let got = said(&db, &b);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!((got[0].1, got[0].2.as_str()), (2, "Belt"));
    assert_eq!(errors(&b)[0].file, "scripts/b.pta");
}

/// What an import can't name: its own mod, a mod that is no dependency, a name the
/// dependency hasn't made `pub`, the mod's own name, a lowercase name, or one name
/// twice.
#[test]
fn what_an_import_cannot_name() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend), minecarts(&backend)];
    let src = "import frostcraft.Chill
import railways.Track
import beltworks.Conveyer
import beltworks.Conveyor as Chill
import beltworks.Conveyor as belt
import beltworks.Conveyor as Belt
import minecarts.Conveyor as Belt

component Chill {
}
";
    let mut db = a_mod(&backend, &[("scripts/c.pta", src)], &deps);
    let b = db.build("frostcraft", &Default::default());
    let got = said(&db, &b);
    assert_eq!(
        got,
        [
            e(
                "P0608",
                1,
                "frostcraft",
                "`frostcraft` is this mod: its own names need no `import`"
            ),
            e(
                "P0608",
                2,
                "railways",
                "frostcraft doesn't depend on railways."
            ),
            e(
                "P0201",
                3,
                "Conveyer",
                "`beltworks` has nothing `pub` named `Conveyer`"
            ),
            e(
                "P0404",
                4,
                "Chill",
                "`Chill` is this mod's own name: import `beltworks.Conveyor` under another with `as`"
            ),
            got[4].clone(),
            e("P0404", 7, "Belt", "`Belt` is imported twice in this file"),
        ]
    );
    assert_eq!(
        (got[4].0, got[4].1, got[4].2.as_str()),
        ("P0401", 5, "belt")
    );
    assert_eq!(
        errors(&b)[2].help.as_deref(),
        Some("did you mean `Conveyor`?")
    );
}

// ---- a name two dependencies share --------------------------------------------------

/// A component two dependencies both declare is neither's written bare: an error
/// wherever a component is named, saying how to say which [X1].
#[test]
fn a_component_two_dependencies_share_is_an_error_where_used() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend), minecarts(&backend)];
    let src = "component Chill {
    needs belt: Conveyor
    sync var n = 0
    on use(player: Player) {
        n = world.count(Conveyor)
        if let c = player.Conveyor { n = 1 }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/c.pta", src)], &deps);
    let b = db.build("frostcraft", &Default::default());
    let got = said(&db, &b);
    let clash =
        "`Conveyor` is a component of both `beltworks` and `minecarts`, so this can't say which.";
    assert_eq!(
        got.iter()
            .map(|g| (g.0, g.1, g.2.as_str(), g.3.as_str()))
            .collect::<Vec<_>>(),
        [
            ("P0609", 2, "Conveyor", clash),
            ("P0609", 5, "Conveyor", clash),
            ("P0609", 6, "Conveyor", clash),
        ]
    );
    assert_eq!(
        errors(&b)[0].help.as_deref(),
        Some(
            "Say which: `beltworks.Conveyor`, or name one for this file with `import beltworks.Conveyor as …` at its top."
        )
    );
    // Qualified, it is that mod's.
    let qualified = "component Chill {
    needs belt: beltworks.Conveyor
    sync var n = 0
    on use(player: Player) {
        belt.slow()
        n = world.count(minecarts.Conveyor) + belt.load
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/c.pta", qualified)], &deps);
    clean(&db.build("frostcraft", &Default::default()));
}

/// A component one dependency declares and this mod also declares is the mod's own
/// written bare, and the dependency's qualified [X1].
#[test]
fn the_mods_own_component_wins_over_a_dependencys() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend)];
    let src = "component Conveyor {
    sync var mine = 1
}
component Chill {
    needs own: Conveyor
    needs theirs: beltworks.Conveyor
    sync var n = 0
    on use(player: Player) {
        n = own.mine + theirs.load
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/c.pta", src)], &deps);
    clean(&db.build("frostcraft", &Default::default()));
}

/// A `was` name may be a dependency's struct's: only the mod's own names are
/// refused, as only they could be what the old name meant [Q7].
#[test]
fn a_was_name_may_be_a_dependencys_struct() {
    let Some(backend) = backend() else { return };
    let base = surface(&backend, "base", "pub struct Collect {\n    n: int\n}\n");
    let src = "pub struct Gather was Collect {\n    n: int\n}\ncomponent C {\n}\n";
    let mut db = a_mod(&backend, &[("scripts/q.pta", src)], &[base]);
    clean(&db.build("questing", &Default::default()));

    let own = "struct Collect {\n    n: int\n}\npub struct Gather was Collect {\n    n: int\n}\n";
    let mut db = a_mod(&backend, &[("scripts/q.pta", own)], &[]);
    let b = db.build("questing", &Default::default());
    let got = said(&db, &b);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!((got[0].0, got[0].2.as_str()), ("P0976", "Collect"));
}

// ---- the pub surface ----------------------------------------------------------------

/// Another mod reads a `pub let` and a `pub var`; a setting that isn't `pub` it
/// can't, and it says so [X4].
#[test]
fn another_mod_reads_pub_lets_and_vars_only() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend)];
    let reads = "component Watch {
    needs belt: Conveyor
    sync var n = 0
    on use(player: Player) {
        n = belt.speed + belt.load
        for other in world.all(Conveyor) { n += other.Conveyor.speed }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/w.pta", reads)], &deps);
    clean(&db.build("frostcraft", &Default::default()));

    let secret = "component Watch {
    needs belt: Conveyor
    sync var n = 0
    on use(player: Player) {
        n = belt.secret
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/w.pta", secret)], &deps);
    let b = db.build("frostcraft", &Default::default());
    assert_eq!(
        said(&db, &b),
        [e(
            "P0231",
            5,
            "secret",
            "`secret` is a setting of `beltworks`'s `Conveyor` that isn't `pub`: another mod reads only its `pub let`s"
        )]
    );
}

/// Another mod's `pub var` is read, never written: the message says whose it is
/// and what to call instead [X4].
#[test]
fn another_mods_pub_var_is_changed_only_by_its_own_mod() {
    let Some(backend) = backend() else { return };
    let deps = [beltworks(&backend)];
    let src = "component Watch {
    needs belt: Conveyor
    on use(player: Player) {
        belt.load = 0
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/w.pta", src)], &deps);
    let b = db.build("frostcraft", &Default::default());
    assert_eq!(
        said(&db, &b),
        [e(
            "P0213",
            4,
            "load",
            "`load` is `beltworks`'s: another mod reads a `pub var`, and only its own mod changes it"
        )]
    );
}

/// Inside its own mod a `pub var` is changed from another component, through a
/// `needs` or a thing's component, with `=` and the compound forms [C3].
#[test]
fn a_pub_var_is_changed_anywhere_in_its_own_mod() {
    let Some(backend) = backend() else { return };
    let src = "pub component Purse {
    pub var coins = 0
    pub var weight = 1.0
}
component Pay {
    needs purse: Purse
    on use(player: Player with Purse) {
        purse.coins += 5
        purse.weight *= 2.0
        player.Purse.coins = player.Purse.coins - 1
        for t in world.all(Purse) { t.Purse.coins -= 1 }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/p.pta", src)], &[]);
    clean(&db.build("wallet", &Default::default()));
}

/// A component reads a component it needs: its vars and its settings [P0909].
#[test]
fn a_needed_components_vars_and_settings_are_read() {
    let Some(backend) = backend() else { return };
    let src = "component Board {
    let size = 3
    sync var points = 0
}
component Show {
    needs board: Board
    sync var shown = 0
    on use(player: Player) {
        shown = board.points + board.size
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/b.pta", src)], &[]);
    clean(&db.build("game", &Default::default()));
}

/// The scripts of the e2e test (`e2e/manifold/tests/surface.rs`): a sibling changes a
/// `pub var` and tells the conveyor, and another mod, naming it by an `import … as`,
/// hears its event and reads its `pub var` and `pub let`.
#[test]
fn an_imported_components_event_is_heard_and_its_surface_read() {
    let Some(backend) = backend() else { return };
    let belts = surface(
        &backend,
        "belts",
        "pub component Conveyor {
    pub let speed = 3
    pub var load = 0
    pub event loaded

    pub fn tell() {
        emit loaded
    }
}

component Loader {
    needs belt: Conveyor

    on use(user: Entity) {
        belt.load += 5
        belt.tell()
    }
}
",
    );
    let watch = "import belts.Conveyor as Belt

component Watch {
    needs belt: Belt
    sync var seen = 0
    sync var fast = 0

    on belt.loaded {
        seen = belt.load
        fast = belt.speed
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/main.pta", watch)], &[belts]);
    clean(&db.build("watch", &Default::default()));
}
