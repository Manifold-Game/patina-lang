//! Rung 10's saves against a running game (O5, Q10): a field added to a map's
//! value applies live; a var that holds items or coins can't be removed, taken away
//! with its component, or started again empty, since the engine keeps what it holds
//! in cells named after it [A6]; renamed with `was`, its cells move with it (E9). A
//! map that holds nothing of the kind is removed with the warning any var gets. Each
//! case is a session that saves as `patina watch` does.

mod review_driver_support;

use patina_manifold::ManifoldLinked;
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
    let b = s.save(&files(
        &HOUSE.replace("    price: int\n", "    price: int\n    featured: bool\n"),
    ));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    assert_eq!(said(&b), []);
}

#[test]
fn a_var_that_holds_items_or_coins_cannot_be_removed() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(
        &HOUSE.replace("    var listings: [int: Listing] = [:]\n", ""),
    ));
    assert!(b.linked.is_none());
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`listings` holds items: removing it would lose them. Empty it in one release, remove it in the next.".into(),
            true
        )]
    );
    let b = s.save(&files(
        &HOUSE.replace("    var bank: [int: Coins] = [:]\n", ""),
    ));
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`bank` holds coins: removing it would lose them. Empty it in one release, remove it in the next.".into(),
            true
        )]
    );
}

/// The engine moves a var's cells through a `was` rename (E9), so a var that holds
/// items or coins may be renamed (Q10's condition).
#[test]
fn a_var_that_holds_items_or_coins_can_be_renamed() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(
        &HOUSE
            .replace(
                "    var listings: [int: Listing] = [:]\n",
                "    var offers: [int: Listing] = [:] was listings\n",
            )
            .replace(
                "    var bank: [int: Coins] = [:]\n",
                "    var vault: [int: Coins] = [:] was bank\n",
            ),
    ));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    assert_eq!(said(&b), []);
}

/// Started again empty, a var that holds items would leave them in cells no entry
/// names: moving it to another audience, or changing it so it can't be carried.
#[test]
fn a_var_that_holds_items_cannot_start_again() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(&HOUSE.replace(
        "    var listings: [int: Listing] = [:]\n",
        "    sync var listings: [int: Listing] = [:]\n",
    )));
    assert!(b.linked.is_none());
    // (With the warning any first var of an audience gets: a new part needs a
    // restart.)
    assert!(
        said(&b).contains(&(
            "P0975",
            "`listings` holds items: moving it to another audience starts every copy of it again empty, which would lose them.".into(),
            true
        )),
        "{:#?}",
        said(&b)
    );
    let b = s.save(&files(&HOUSE.replace(
        "    var bank: [int: Coins] = [:]\n",
        "    var bank: [int: int] = [:]\n",
    )));
    let w = said(&b);
    assert_eq!(w.len(), 1, "{w:#?}");
    assert_eq!((w[0].0, w[0].2), ("P0975", true));
    assert!(w[0].1.starts_with("`bank` holds coins: as "), "{w:#?}");
}

#[test]
fn a_component_whose_vars_hold_items_cannot_be_removed() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files("pub amount Coins\n"));
    assert!(b.linked.is_none());
    let w = said(&b);
    assert_eq!(w.len(), 1, "{w:#?}");
    assert_eq!(w[0].0, "P0975");
    assert!(
        w[0].1
            .starts_with("this save removes the component `House`, whose `")
    );
}

#[test]
fn a_map_that_holds_nothing_unique_is_removed_as_any_var_is() {
    let Some(mut s) = session() else { return };
    let b = s.save(&files(
        &HOUSE.replace("    var scores: [int: int] = [:]\n", ""),
    ));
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

/// Map values whose struct holds more than one coin or stack keep each in a cell of
/// its own (`sales/7/item`); one that holds one keeps it in the entry's cell
/// (`lots/7`) [I5].
const CELLS: &str = "pub amount Coins

struct Sale {
    price: Coins
    item: ItemStack
    extra: ItemStack
    note: int
}

struct Lot {
    item: ItemStack
    note: int
}

component House {
    var sales: [int: Sale] = [:]
    var lots: [int: Lot] = [:]
}
";

/// Final list D11, the compiler's half: a save that changes which cells a map's
/// items are kept in leaves what the old cells hold where no entry names it. The
/// var still holds items, and its kind is a record either way, so nothing said so:
/// taking a holding field out of the value's struct, or giving a struct with one a
/// second (its first moves from the entry's cell to one of its own), applied live.
#[test]
fn a_save_that_moves_a_maps_items_to_other_cells_is_refused() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-auction", assets(&["test-patina"]));
    let b = s.save(&files(CELLS));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));

    // A holding field taken out: its cell is named no more.
    let b = s.save(&files(&CELLS.replace("    extra: ItemStack\n", "")));
    assert!(b.linked.is_none(), "refused: {:#?}", said(&b));
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`sales` keeps coins or stacks in `sales/<key>/extra`, which this save no longer names: that would lose them.".into(),
            true
        )]
    );

    // A second holding field for a struct with one: its first leaves the entry's
    // cell for one of its own.
    let b = s.save(&files(&CELLS.replace(
        "    item: ItemStack\n    note: int\n}\n\ncomponent",
        "    item: ItemStack\n    bonus: ItemStack\n    note: int\n}\n\ncomponent",
    )));
    assert!(b.linked.is_none(), "refused: {:#?}", said(&b));
    assert_eq!(
        said(&b),
        [(
            "P0975",
            "`lots` keeps coins or stacks in `lots/<key>`, which this save no longer names: that would lose them.".into(),
            true
        )]
    );

    // A third holding field beside two, or a plain field, names every cell it did.
    let b = s.save(&files(&CELLS.replace(
        "    extra: ItemStack\n",
        "    extra: ItemStack\n    gift: ItemStack\n    sold: bool\n",
    )));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    assert_eq!(said(&b), []);
}

/// Play kit finding 7: a live edit of rung 10's auction house logs "client code did
/// not reload: ... its components changed" though its server code reloads. The
/// compiler's half: the same source declares the same bytes, in a session or a new
/// one, and so does an edit to a body. The kit's edit (`let listing_time = 24h` to
/// `1min`) changes a setting's default, which the settings part
/// (`auction_house--settings`) declares as its `default`, and nothing else: a
/// component change the server migrates live. The refusal was the client's
/// (`ModOrchestrator::reload_backend` refused any change to a component on any
/// side, the engine's `manifold-wasm-host-core/src/reload.rs`), not the compiler's;
/// the engine's fix (a client reload compares only the components the client runs,
/// `a_client_reload_ignores_a_change_to_server_only_components`) is on its
/// `incoming/live-reload`, unlanded at 2026-12-04.
#[test]
fn kit_finding_7_a_settings_edit_changes_only_its_default() {
    use review_driver_support::{edit, scripts, session_of};
    let Some(backend) = backend() else { return };
    let files = scripts("patina-auction");
    let declarations = |s: &mut Session, files: &Files| {
        let b = s.save(files);
        let linked = b.linked.as_ref();
        linked
            .unwrap_or_else(|| panic!("{:#?}", s.rendered(&b)))
            .manifold()
            .declarations
            .clone()
    };
    let mut s = session_of(&backend, "patina-auction");
    let first = declarations(&mut s, &files);
    let fresh = declarations(&mut session_of(&backend, "patina-auction"), &files);
    assert!(fresh == first, "the same source, the same declarations");
    let file = "scripts/auction_house.pta";
    let body = edit(
        &files,
        file,
        "That's your own listing.",
        "That is your own listing.",
    );
    assert!(
        declarations(&mut s, &body) == first,
        "an edit to a body declares nothing new"
    );
    // A duration setting's default is its seconds, an `F64`: 24h, then a minute.
    let shorter = edit(
        &files,
        file,
        "let listing_time = 24h",
        "let listing_time = 1min",
    );
    let now = declarations(&mut s, &shorter);
    let (day, minute) = (86_400f64.to_le_bytes(), 60f64.to_le_bytes());
    let mut expected = first.clone();
    let mut at = 0;
    let mut found = 0;
    while let Some(i) = expected[at..].windows(8).position(|w| w == day) {
        expected[at + i..at + i + 8].copy_from_slice(&minute);
        at += i + 8;
        found += 1;
    }
    // Once in each side's manifest: shared, server and client.
    assert_eq!(found, 3);
    assert!(
        now == expected,
        "the settings part's default, and nothing else, changed"
    );
}
