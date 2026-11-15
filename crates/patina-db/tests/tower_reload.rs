//! Rung 9's reload shapes: what a save that adds a timer, rewrites its interval or
//! takes it out does to the component's saved parts and to the timers the engine
//! is told, and what the reload check says of it; and an entity var added.
//!
//! A timer is the engine's: the mod declares it by a number, and the engine keeps
//! its time with the entity. Nothing of a timer is in the component's saved parts.
//! The number is from the timer's name, which is its component and its interval as
//! written: a timer whose code is edited keeps its number and so its time, and one
//! whose interval is rewritten is a new timer, which the engine starts.
//!
//! (When a timer was a paused call it kept that call in a hidden saved var, named
//! by the interval as written for the same reason. This test was of that var's
//! coming and going; it is of the declared number now.)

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

/// After a save of `text`: the names of the Beacon's own saved fields, the timers
/// the engine is told (each its number and its name), and what the reload check
/// said of the save.
#[allow(clippy::type_complexity)]
fn saved(
    s: &mut Session,
    backend: &Backend,
    text: &str,
) -> (Vec<String>, Vec<(u64, String)>, Vec<(&'static str, String)>) {
    let b = s.save(text);
    let warned = warnings(&b);
    let linked = b
        .linked
        .as_ref()
        .unwrap_or_else(|| panic!("{:#?}", all_said(&b)));
    let decls = declared(backend, linked);
    let fields = schema_of(&decls, "beacon")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let timers =
        review_backend_support::items(review_backend_support::at(&decls, "script.entity_timers"))
            .iter()
            .map(|t| {
                (
                    review_backend_support::uint(review_backend_support::at(t, "id")),
                    review_backend_support::text(review_backend_support::at(t, "name")).to_string(),
                )
            })
            .collect();
    (fields, timers, warned)
}

#[test]
fn a_timer_added_rewritten_or_taken_out() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend);
    let (plain, timers, said) = saved(&mut s, &backend, BEACON);
    assert_eq!(plain, ["beats"]);
    assert_eq!(timers, []);
    assert_eq!(said, []);

    // A timer added: the engine is told of it, the saved fields are what they
    // were, and there is nothing to say.
    let timed = BEACON.replace(
        "    on use",
        "    on every 0.5s {\n        beats += 1\n    }\n    on use",
    );
    let (with, first, said) = saved(&mut s, &backend, &timed);
    assert_eq!(said, []);
    assert_eq!(with, plain, "no saved field stands behind a timer");
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].1, "Beacon.every 0.5s");

    // Its body edited: the same timer, which keeps its time.
    let louder = timed.replace(
        "beats += 1\n    }\n    on use",
        "beats += 2\n    }\n    on use",
    );
    let (fields, same, said) = saved(&mut s, &backend, &louder);
    assert_eq!((fields, said), (plain.clone(), vec![]));
    assert_eq!(same, first);

    // Its interval rewritten: another timer, with a number of its own, which the
    // engine starts; the old one is declared no more.
    let slower = louder.replace("0.5s", "2s");
    let (fields, other, said) = saved(&mut s, &backend, &slower);
    assert_eq!((fields, said), (plain.clone(), vec![]));
    assert_eq!(other.len(), 1, "{other:?}");
    assert_eq!(other[0].1, "Beacon.every 2s");
    assert_ne!(
        other[0].0, first[0].0,
        "a rewritten interval is a new timer"
    );

    // Two written alike are two timers.
    let twice = slower.replace(
        "    on use",
        "    on every 2s {\n        beats += 10\n    }\n    on use",
    );
    let (fields, two, said) = saved(&mut s, &backend, &twice);
    assert_eq!((fields, said), (plain.clone(), vec![]));
    assert_eq!(two.len(), 2, "{two:?}");
    assert_eq!(two[0], other[0], "the first of them is the one it was");
    assert_eq!(two[1].1, "Beacon.every 2s#2");
    assert_ne!(two[1].0, two[0].0);

    // Taken out: none declared, and nothing is said. A var of the creator's that
    // goes is still said.
    let (none, timers, said) = saved(&mut s, &backend, BEACON);
    assert_eq!((none, timers, said), (plain, vec![], vec![]));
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

/// A mod last built when a timer was a paused call has, in its ledger, the hidden
/// var that call was kept in among the component's saved fields. Built now, the
/// field is gone, so the part has a new version; the reload check says nothing of
/// the field's going (no creator wrote it); and the timer is declared to the
/// engine, which starts it as it starts any timer new to an entity.
#[test]
fn a_mod_last_built_when_a_timer_was_a_paused_call() {
    let Some(backend) = backend() else { return };
    let timed = BEACON.replace(
        "    on use",
        "    on every 0.5s {\n        beats += 1\n    }\n    on use",
    );
    let hidden = format!("beats:int,{}1299709:Task?", patina_sema::TIMER_VAR);
    let mut s = Session::new(&backend);
    s.ledger = ShapeLedger::parse(&format!("beacon 1 {hidden}\n")).expect("a ledger");
    let (fields, timers, said) = saved(&mut s, &backend, &timed);
    assert_eq!(fields, ["beats"]);
    assert_eq!(timers.len(), 1);
    assert_eq!(said, [], "its going is no loss to report");
    assert_eq!(
        s.ledger.rows("beacon"),
        [(1, hidden), (2, "beats:int".to_string())],
        "the part's saved shape changed, so its version did"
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
