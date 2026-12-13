//! A call table's trait lines, and the router's reading of them: a mod alone lists
//! its own offers, and a trait's event is heard by its id from whatever mod raises it.

use std::collections::BTreeMap;

use patina_link::generic::calls::{CallTable, Hears, Offer, Raises, Router, trait_event_id};

fn heard_through(module: &str, event: u64) -> Hears {
    Hears {
        module: module.into(),
        event,
        signature: 7,
        name: format!("{module}::Weighs.tipped"),
        of_trait: true,
    }
}

#[test]
fn trait_lines_read_back_as_written() {
    let table = CallTable {
        raises: vec![Raises {
            event: 1,
            signature: 2,
            name: "garden::Scale.tipped".into(),
            of_trait: true,
        }],
        hears: vec![heard_through("shapes", 3)],
        ..CallTable::default()
    };
    let text = table.write();
    assert!(text.contains("raise-trait 0000000000000001"), "{text}");
    assert!(
        text.contains("hear-trait shapes 0000000000000003"),
        "{text}"
    );
    assert_eq!(CallTable::read(&text), Ok(table));
}

#[test]
fn a_mod_alone_lists_its_own_offers() {
    let table = CallTable {
        offers: vec![Offer {
            unit: 11,
            find: 22,
            trait_key: "::Named".into(),
        }],
        ..CallTable::default()
    };
    let r = Router::alone("", table).expect("registers");
    assert_eq!(r.offers(22), [(0, 11)]);
}

/// A mod that hears a trait's event names the trait's mod, which may be itself or
/// one that never raises it: the router checks neither, and hands the event to it
/// by the trait's id, whichever mod raised it.
#[test]
fn a_traits_event_is_heard_by_its_id_from_any_mod() {
    let id = trait_event_id(0xfeed, "tipped");
    assert_ne!(id, trait_event_id(0xfeed, "rang"));
    assert_ne!(id, trait_event_id(0xbeef, "tipped"));
    let mut r = Router::new();
    let shapes = CallTable {
        hears: vec![heard_through("shapes", id)],
        ..CallTable::default()
    };
    r.register("shapes", &BTreeMap::new(), shapes)
        .expect("hears its own trait's event");
    let garden = CallTable {
        raises: vec![Raises {
            event: id,
            signature: 7,
            name: "garden::Scale.tipped".into(),
            of_trait: true,
        }],
        ..CallTable::default()
    };
    let deps = BTreeMap::from([("shapes".to_string(), false)]);
    r.register("garden", &deps, garden).expect("raises it");
    let yard = CallTable {
        hears: vec![heard_through("shapes", id)],
        ..CallTable::default()
    };
    r.register("yard", &deps, yard)
        .expect("hears a mod it doesn't depend on");
    assert_eq!(r.hearers(id), [0, 2]);
}
