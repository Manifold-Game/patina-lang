//! A struct renamed with `was` (`struct Gather: QuestTask was Collect`) changes no
//! persist version [Q7]: the shape ledger's shape column spells a struct-typed var's
//! struct by the name it had when the row was written, and a build reads a row's old
//! name as the struct's name now. A ledger written before keeps reading: its rows
//! spell the old name, and stay the release. Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, shape_renamed};
use review_backend_support::*;

/// A mod built save after save, each against the ledger the last one left, as a
/// publish leaves it.
struct Saves {
    db: Db,
    ledger: ShapeLedger,
}

impl Saves {
    fn new(backend: &Arc<Backend>, ledger: ShapeLedger) -> Self {
        let mut db = Db::new(Arc::clone(backend));
        db.set_assets(assets());
        db.set_release(true);
        Saves { db, ledger }
    }

    fn save(&mut self, src: &str) -> Build {
        self.db.set_file("scripts/tally.pta", src.to_string());
        let b = self.db.build(MOD, &self.ledger);
        assert!(!b.has_errors(), "{:#?}", b.diagnostics);
        self.ledger = b.ledger.clone();
        b
    }
}

/// The version a build declares for `part`, and whether it is a new one (a
/// draft the ledger it was built against hadn't had).
fn declared(b: &Build, part: &str) -> (u16, bool) {
    let linked = b.linked.as_ref().expect("the build links");
    let shape = patina_db::ReloadShape::from_component(&linked.component)
        .expect("the component carries its shape");
    let p = &shape.parts[part];
    (
        p.version.expect("a version"),
        b.drafts.iter().any(|d| d == part),
    )
}

const COLLECT: &str = "struct Collect {
    n: int = 0
}

component Tally {
    var last: Collect? = none
    var all: [int: Collect] = [:]
    var count = 0
}
";

fn gather(was: &str) -> String {
    COLLECT
        .replace("struct Collect {", &format!("struct Gather{was} {{"))
        .replace("Collect", "Gather")
        .replace("struct Gather was Gather", "struct Gather was Collect")
}

/// The part that holds the vars, and its row's shape in the ledger.
fn the_part(l: &ShapeLedger) -> (String, String) {
    let parts: Vec<String> = l
        .parts()
        .into_iter()
        .filter(|p| l.rows(p).iter().any(|(_, s)| s.contains("last:")))
        .collect();
    assert_eq!(parts.len(), 1, "{}", l.text());
    let rows = l.rows(&parts[0]);
    (parts[0].clone(), rows.last().unwrap().1.clone())
}

#[test]
fn a_struct_renamed_with_was_keeps_its_parts_version() {
    let Some(backend) = backend() else { return };
    let mut s = Saves::new(&backend, ShapeLedger::default());
    s.save(COLLECT);
    let (part, shape) = the_part(&s.ledger);
    assert_eq!(shape, "last:Collect?,all:[int:Collect],count:int");
    let released = s.ledger.text();

    // Renamed, the old name in its `was`: the release, and the ledger as it was.
    let renamed = gather(" was Collect");
    assert!(renamed.contains("var last: Gather? = none"), "{renamed}");
    let b = s.save(&renamed);
    assert_eq!(declared(&b, &part), (1, false), "{}", b.ledger.text());
    assert!(b.drafts.is_empty(), "{:?}", b.drafts);
    assert_eq!(s.ledger.text(), released, "the row still spells `Collect`");

    // A real change after it is the next version, spelt as the struct is named now.
    let wider = renamed.replace("    n: int = 0\n", "    n: int = 0\n    m: int = 0\n");
    let b = s.save(&wider);
    assert_eq!(declared(&b, &part), (2, true));
    assert_eq!(
        the_part(&s.ledger).1,
        "last:Gather?,all:[int:Gather],count:int"
    );
}

/// A ledger a release wrote before this build (the old name in its rows, kinds and
/// all) keeps reading after the rename: the rename is no draft.
#[test]
fn a_ledger_written_before_the_rename_keeps_reading() {
    let Some(backend) = backend() else { return };
    let mut first = Saves::new(&backend, ShapeLedger::default());
    first.save(COLLECT);
    // The file as a release wrote it, read back.
    let written = ShapeLedger::parse(&first.ledger.text()).expect("the ledger reads");
    let (part, _) = the_part(&written);
    let mut s = Saves::new(&backend, written.clone());
    let b = s.save(&gather(" was Collect"));
    assert_eq!(declared(&b, &part), (1, false));
    assert_eq!(s.ledger, written);
}

/// Without the `was`, `Gather` is another struct: the part is a draft of the next
/// version, as any change of a var's type is.
#[test]
fn a_struct_renamed_without_was_is_a_draft() {
    let Some(backend) = backend() else { return };
    let mut s = Saves::new(&backend, ShapeLedger::default());
    s.save(COLLECT);
    let (part, _) = the_part(&s.ledger);
    let b = s.save(&gather(""));
    assert_eq!(declared(&b, &part), (2, true));
}

/// The shape column read with the renames: a word that is an old name is the
/// struct's name now, wherever it stands in a type; a var's name, another type's and
/// a word that only contains the old name are left.
#[test]
fn a_shape_reads_old_struct_names_as_todays() {
    let renamed = vec![(
        "Harvest".to_string(),
        vec!["Gather".to_string(), "Collect".to_string()],
    )];
    assert_eq!(
        shape_renamed(
            "last:Collect?,all:[int:Gather],picks:[Collect],collect:int,more:Collected",
            &renamed
        ),
        "last:Harvest?,all:[int:Harvest],picks:[Harvest],collect:int,more:Collected"
    );
    assert_eq!(shape_renamed("", &renamed), "");
    assert_eq!(shape_renamed("n:int", &[]), "n:int");
}
