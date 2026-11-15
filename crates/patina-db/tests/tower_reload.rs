//! Rung 9's reload shapes: what a save that adds a timer, rewrites its interval or
//! takes it out does to the component's saved parts, and what the reload check says
//! of it; and an entity var added.
//!
//! A timer keeps its paused call in a var no source can name. That var is named by
//! the interval as written, as the timer's waits are: a timer whose interval is
//! rewritten is a new timer, with a var of its own that starts empty, so the new
//! timer is started (the old one's call is lost with its waits, and its var goes).
//! Named by its place instead, the new timer would find the old one's lost call in
//! its var and never start.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_manifold::package::ShapeLedger;
use patina_sema::Assets;
use review_backend_support::{backend, declared, schema_of};

/// One mod's script saved over and over, as `patina watch` saves it: a database
/// that lives across the saves, and the shape ledger each build leaves the next.
struct Session {
    db: Db,
    ledger: ShapeLedger,
}

impl Session {
    fn new(backend: &Arc<Backend>) -> Self {
        let mut db = Db::new(Arc::clone(backend));
        db.set_assets(Assets::default());
        Session {
            db,
            ledger: ShapeLedger::default(),
        }
    }

    /// Save: the mod's one script is `text` now.
    fn save(&mut self, text: &str) -> Build {
        self.db.set_file("scripts/beacon.pta", text.to_string());
        let b = self.db.build("beacon", &self.ledger);
        if b.linked.is_some() {
            self.ledger = b.ledger.clone();
        }
        b
    }
}

/// What a build said, for a test that did not expect it.
fn all_said(b: &Build) -> Vec<String> {
    b.diagnostics
        .iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

/// The reload check's warnings of a build: (code, message).
fn warnings(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.code.starts_with("P097"))
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

const BEACON: &str = "component Beacon {
    var beats = 0
    on use(by: Player) {
        beats += 1
    }
}
";

/// The names of the Beacon's own saved fields after a save of `text`, and what the
/// reload check said of the save.
fn saved(
    s: &mut Session,
    backend: &Backend,
    text: &str,
) -> (Vec<String>, Vec<(&'static str, String)>) {
    let b = s.save(text);
    let warned = warnings(&b);
    let linked = b
        .linked
        .as_ref()
        .unwrap_or_else(|| panic!("{:#?}", all_said(&b)));
    let fields = schema_of(&declared(backend, linked), "beacon")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    (fields, warned)
}

#[test]
fn a_timer_added_rewritten_or_taken_out() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend);
    let (plain, said) = saved(&mut s, &backend, BEACON);
    assert_eq!(plain, ["beats"]);
    assert_eq!(said, []);

    // A timer added: one more saved field, the timer's own, and nothing to say.
    let timed = BEACON.replace(
        "    on use",
        "    on every 0.5s {\n        beats += 1\n    }\n    on use",
    );
    let (with, said) = saved(&mut s, &backend, &timed);
    assert_eq!(said, []);
    assert_eq!(with.len(), 2, "{with:?}");
    assert_eq!(with[0], "beats");
    let first = with[1].clone();
    assert!(first.starts_with(patina_sema::TIMER_VAR), "{first}");

    // Its body edited: the same timer, the same field.
    let louder = timed.replace(
        "beats += 1\n    }\n    on use",
        "beats += 2\n    }\n    on use",
    );
    let (same, said) = saved(&mut s, &backend, &louder);
    assert_eq!((same, said), (with.clone(), vec![]));

    // Its interval rewritten: another timer, with a field of its own; the old one's
    // field goes, and the check does not call that a loss.
    let slower = louder.replace("0.5s", "2s");
    let (other, said) = saved(&mut s, &backend, &slower);
    assert_eq!(said, []);
    assert_eq!(other.len(), 2, "{other:?}");
    assert!(other[1].starts_with(patina_sema::TIMER_VAR), "{other:?}");
    assert_ne!(other[1], first, "a rewritten interval is a new timer");

    // Two written alike are two timers.
    let twice = slower.replace(
        "    on use",
        "    on every 2s {\n        beats += 10\n    }\n    on use",
    );
    let (two, said) = saved(&mut s, &backend, &twice);
    assert_eq!(said, []);
    assert_eq!(two.len(), 3, "{two:?}");
    assert_eq!(two[1], other[1], "the first of them is the one it was");
    assert_ne!(two[2], two[1]);

    // Taken out: its fields go, and nothing is said of them. A var of the
    // creator's that goes is still said.
    let (none, said) = saved(&mut s, &backend, BEACON);
    assert_eq!((none, said), (plain, vec![]));
    let bare = BEACON
        .replace("    var beats = 0\n", "")
        .replace("beats += 1", "by.tell(\"Beat.\")");
    let b = s.save(&bare);
    assert!(b.linked.is_some(), "{:#?}", all_said(&b));
    assert_eq!(
        warnings(&b),
        [(
            "P0972",
            "every copy of `Beacon` loses `beats`: no var has its name any more".to_string()
        )]
    );
}

#[test]
fn an_entity_var_added() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend);
    saved(&mut s, &backend, BEACON);
    let keeps = BEACON.replace(
        "    var beats = 0\n",
        "    var beats = 0\n    var last: Entity? = none\n",
    );
    let b = s.save(&keeps);
    assert_eq!(warnings(&b), [], "a var added starts at its starting value");
    let linked = b.linked.as_ref().expect("it links");
    let fields = schema_of(&declared(&backend, linked), "beacon");
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[1].0, "last");
    // Saved as the engine's own reference to an entity: its lasting id is what a
    // save keeps.
    let kind = format!("{:?}", fields[1].1);
    assert!(kind.contains("EntityRef"), "{kind}");
    // Saved again with the var as it is: the same var, and nothing to say of it.
    let again = keeps.replace("beats += 1", "beats += 2");
    assert_ne!(again, keeps);
    let b = s.save(&again);
    assert!(b.linked.is_some(), "{:#?}", all_said(&b));
    assert_eq!(
        warnings(&b),
        [],
        "an entity var is the same var at the next save"
    );
}
