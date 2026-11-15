//! Rung 10's saves against a running game (O5, Q10): a field added to a map's
//! value applies live; a var that holds items or coins can't be removed, renamed
//! or taken away with its component, since the engine keeps what it holds in cells
//! named after it, which a save does not move [A6]. A map that holds nothing of the
//! kind is removed with the warning any var gets. Each case is a session that saves
//! as `patina watch` does.

mod review_driver_support;

use std::collections::BTreeMap;

use patina_db::Build;
use review_driver_support::{Session, assets, backend};

type Files = BTreeMap<String, String>;

const HOUSE: &str = "pub amount Coins

struct Listing {
    seller: Player
    item: ItemStack
    price: int
}

component House {
    var listings: [int: Listing] = [:]
    var bank: [int: Coins] = [:]
    var scores: [int: int] = [:]
    var next = 1
}
";

fn files(text: &str) -> Files {
    [("scripts/house.pta".to_string(), text.to_string())].into()
}

fn session() -> Option<Session> {
    let backend = backend()?;
    let mut s = Session::new(&backend, "patina-auction", assets(&["test-patina"]));
    let b = s.save(&files(HOUSE));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    Some(s)
}

/// What the reload check says of a build: (code, message, an error).
fn said(b: &Build) -> Vec<(&'static str, String, bool)> {
    b.diagnostics
        .iter()
        .filter(|d| d.code.starts_with("P097"))
        .map(|d| (d.code, d.message.clone(), d.is_error()))
        .collect()
}

#[test]
fn a_field_added_to_a_maps_value_applies_live() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(&HOUSE.replace(
        "    price: int\n",
        "    price: int\n    featured: bool\n",
    )));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    assert_eq!(said(&b), []);
}

#[test]
fn a_var_that_holds_items_or_coins_cannot_be_removed() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(&HOUSE.replace(
        "    var listings: [int: Listing] = [:]\n",
        "",
    )));
    assert!(b.linked.is_none());
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`listings` holds items: removing it would lose them. Empty it in one release, remove it in the next.".into(),
            true
        )]
    );
    let b = s.save(&files(&HOUSE.replace("    var bank: [int: Coins] = [:]\n", "")));
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`bank` holds coins: removing it would lose them. Empty it in one release, remove it in the next.".into(),
            true
        )]
    );
}

#[test]
fn a_var_that_holds_items_cannot_be_renamed() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(&HOUSE.replace(
        "    var listings: [int: Listing] = [:]\n",
        "    var offers: [int: Listing] = [:] was listings\n",
    )));
    assert!(b.linked.is_none());
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`offers` was `listings`, which holds items: they stay where `listings` kept them, so renaming it would lose them.".into(),
            true
        )]
    );
}

#[test]
fn a_component_whose_vars_hold_items_cannot_be_removed() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files("pub amount Coins\n"));
    assert!(b.linked.is_none());
    let w = said(&b);
    assert_eq!(w.len(), 1, "{w:#?}");
    assert_eq!(w[0].0, "P0975");
    assert!(w[0].1.starts_with("this save removes the component `House`, whose `"));
}

#[test]
fn a_map_that_holds_nothing_unique_is_removed_as_any_var_is() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(&HOUSE.replace("    var scores: [int: int] = [:]\n", "")));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    assert_eq!(
        said(&b),
        [(
            "P0972",
            "every copy of `House` loses `scores`: no var has its name any more".into(),
            false
        )]
    );
}
