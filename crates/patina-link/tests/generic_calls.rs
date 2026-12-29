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
        handler: 9,
        by: "W.tipped".into(),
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

/// A unit offers a trait once, whichever mod declares the offer: the second mod is
/// refused as it is registered, naming both, by the trait's key and not its shape or
/// functions; another unit, or another trait, is no clash.
#[test]
fn a_second_mods_offer_of_a_trait_for_one_unit_is_refused() {
    let offers = |unit, find, key: &str| CallTable {
        offers: vec![Offer {
            unit,
            find,
            trait_key: key.into(),
        }],
        ..CallTable::default()
    };
    let none = BTreeMap::new();
    let mut r = Router::new();
    r.register("wicks", &none, offers(11, 22, "lights::Glows"))
        .expect("the first offer");
    r.register("lamps", &none, offers(12, 22, "lights::Glows"))
        .expect("another unit");
    r.register("dims", &none, offers(11, 23, "lights::Dims"))
        .expect("another trait");
    // Built against another shape of the trait, so found by another id.
    let why = r
        .register("flames", &none, offers(11, 99, "lights::Glows"))
        .expect_err("a second offer");
    assert!(
        why.contains("`flames`") && why.contains("`wicks`") && why.contains("`lights::Glows`"),
        "{why}"
    );
    assert_eq!(r.index("flames"), None, "it isn't loaded");
    assert_eq!(r.offers(22), [(0, 11), (1, 12)]);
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
    // From the raising mod, whose own handlers of it hear it by its unit's event.
    let mods: Vec<usize> = r.hearers(1, id).iter().map(|h| h.module).collect();
    assert_eq!(mods, [0, 2]);
    let names: Vec<String> = r.hearers(2, id).into_iter().map(|h| h.by).collect();
    assert_eq!(names, ["shapes::W.tipped"]);
}
