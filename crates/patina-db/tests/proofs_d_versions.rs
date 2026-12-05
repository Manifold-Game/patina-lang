//! Saved state across versions (proofs-d): what a release's change to a component
//! does to the values a game saved [O5]. Each save is built against the ledger the
//! one before it left, as `patina watch` builds them. Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_manifold::package::ShapeLedger;
use review_backend_support::*;

/// A mod built save after save, each against the ledger the last one left.
struct Saves {
    db: Db,
    ledger: ShapeLedger,
}

impl Saves {
    fn new(backend: &Arc<Backend>) -> Self {
        let mut db = Db::new(Arc::clone(backend));
        db.set_assets(assets());
        db.set_release(true);
        Saves {
            db,
            ledger: ShapeLedger::default(),
        }
    }

    fn save(&mut self, src: &str) -> Build {
        self.db.set_file("scripts/tally.pta", src.to_string());
        let b = self.db.build(MOD, &self.ledger);
        assert!(!b.has_errors(), "{:#?}", b.diagnostics);
        self.ledger = b.ledger.clone();
        b
    }
}

/// What a save says of the values a game keeps: each diagnostic's code and words.
fn said(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// O5: safe widening converts by itself. An `int` var made a `float`, or made `int?`,
/// keeps the saved value: the save says nothing of starting it again. A change that
/// can't convert (an `int` made a `string`) is said (P0971).
#[test]
fn an_int_made_a_float_keeps_its_value() {
    let Some(backend) = backend() else { return };
    for (before, after) in [
        ("    var n = 3\n", "    var n = 3.0\n"),
        ("    var n = 3\n", "    var n: int? = 3\n"),
    ] {
        let mut s = Saves::new(&backend);
        let first = s.save(&format!("component Tally {{\n{before}}}\n"));
        assert!(said(&first).is_empty(), "{:?}", said(&first));
        let b = s.save(&format!("component Tally {{\n{after}}}\n"));
        assert!(
            said(&b).is_empty(),
            "{before:?} to {after:?}: {:?}",
            said(&b)
        );
    }
    // Not a widening: said, and the var starts again.
    let mut s = Saves::new(&backend);
    s.save("component Tally {\n    var n = 3\n}\n");
    let b = s.save("component Tally {\n    var n = \"three\"\n}\n");
    assert_eq!(
        said(&b).iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        ["P0971"],
        "{:?}",
        said(&b)
    );
}

/// O5: a wider range widens by itself: a setting of `1..8` made `0..16` keeps the
/// saved value, and the save says nothing of starting it again (a range is a
/// setting's type, never a var's: P0933).
#[test]
fn a_wider_range_keeps_its_value() {
    let Some(backend) = backend() else { return };
    for (before, after) in [("    let size: 1..8 = 2\n", "    let size: 0..16 = 2\n")] {
        let mut s = Saves::new(&backend);
        let first = s.save(&format!("component Tally {{\n{before}}}\n"));
        assert!(said(&first).is_empty(), "{:?}", said(&first));
        let b = s.save(&format!("component Tally {{\n{after}}}\n"));
        assert!(
            said(&b).is_empty(),
            "{before:?} to {after:?}: {:?}",
            said(&b)
        );
    }
}
