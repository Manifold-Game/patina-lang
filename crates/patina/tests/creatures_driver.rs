//! Rung 12, the driver: a brain file names another mod's function as
//! `Script("mod:name")`, checked against that mod's `pub` surface, which says
//! which of its functions compute only [H2, H3, X4]. The driver opens each
//! `--with` dependency as a mod of its own and checks it for that, and a save of
//! the dependency is a change to the build.

mod review_driver_support;

use std::path::PathBuf;
use std::rc::Rc;

use patina::disk::MemDisk;
use review_driver_support::{backend, edit, session};

const HERD: &str = "pub component Herd {
    var alarm = 0
    pub fn flee_score() -> float {
        return 0.5
    }
}
";

const BRAIN: &str = r#"Brain(
    id: "game:bird",
    memories: [],
    kind: Some(Full(activities: [
        (id: "game:idle", tree: "game:idle_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("base:flee_score"), max: 1.0)]),
    ])),
)
"#;

/// A library `base` at `with/base`, and the mod `game` at `mod`, whose brain
/// scores with `base:flee_score`.
fn disk() -> Rc<MemDisk> {
    let disk = Rc::new(MemDisk::new());
    disk.put("with/base/mod.toml", "[package]\nid = \"base\"\n");
    disk.put("with/base/scripts/herd.pta", HERD);
    disk.put(
        "mod/mod.toml",
        "[package]\nid = \"game\"\n\n[deps]\nbase = \"^0.1\"\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    disk.put("mod/data/brains/bird.ron", BRAIN);
    disk.put(
        "mod/scripts/bird.pta",
        "component Bird {\n    needs brain: Brain\n}\n",
    );
    disk
}

#[test]
fn a_dependencys_verdict_reaches_the_brain_that_names_it() {
    let Some(backend) = backend() else { return };
    let disk = disk();
    let mut s = session(&disk, &backend, &[PathBuf::from("with/base")]);
    let out = s.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);

    // The library's score starts changing something: the watch sees the save,
    // and the brain that names it is told.
    edit(
        &disk,
        "with/base/scripts/herd.pta",
        "        return 0.5",
        "        alarm += 1\n        return 0.5",
    );
    assert!(s.look() != *s.record(), "the watch sees the library's save");
    let out = s.build(false, false).unwrap();
    assert_eq!(out.codes(), ["P0491"], "{:#?}", out.diagnostics);
    assert_eq!(out.raw[0].file, "data/brains/bird.ron");
    assert_eq!(
        out.raw[0].message,
        "`base:flee_score` is a consideration here, so it can only work things out, and `base` doesn't say it computes only"
    );

    // Back as it was: it builds again.
    disk.put("with/base/scripts/herd.pta", HERD);
    let out = s.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
}
