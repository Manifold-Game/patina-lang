//! TIER-2 D7 and D8 in the engine: the test mod `tests/mods/patina-screen-rows`.
//!
//! - `a_screen_repeats_a_row_per_synced_struct` (D8): the shop syncs its offers, a
//!   list of structs, to its owner; the shop's screen, drawn on the player's machine,
//!   shows a row per offer, each binding the struct's fields by their names.
//! - `a_rows_button_is_greyed_by_a_comparison` (D7): a row's button is enabled while
//!   the player's charge is at least the row's cost (`Ge`), and a label shows while the
//!   charge is below 50 (`Lt`).
//! - `a_rows_press_asks_for_its_own_value` (D7, D8): pressing a row's button sends the
//!   row's kind to the shop's request, which buys it; the screen follows the charge
//!   down, and a greyed button can't be pressed.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_ui_runtime::ScreenPart;
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-screen-rows";
const PACK: &str = "patina-e2e-screen-rows";
/// The shop on the player's body: its server part and its owner's.
const SHOP: &str = "patina-screen-rows:shop";
const SHOP_OWNER: &str = "patina-screen-rows:shop--owner";
/// The shop's screen (`assets/ui/screens/shop.ui.ron`), about the player.
const SHOP_SCREEN: &str = "patina-screen-rows:shop";
const DT: f32 = 1.0 / 60.0;

struct Rig {
    _session: Session,
    server: Server,
    viewer: Viewer,
    body: u64,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[SHOP, SHOP_OWNER], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut viewer = server
        .join_viewer("Buyer", ViewerOptions { player_model: None })
        .expect("a player joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 60)
        .unwrap();
    let peer = viewer.player_id().expect("joined");
    let body = support::body_of(&mut server, peer).expect("the player's body");
    let mut rig = Rig {
        _session: session,
        server,
        viewer,
        body,
        _tmp: tmp,
    };
    // The shop's `on start` has filled its offers, and its owner has them.
    rig.step(10);
    manifold_client_state::screens::open_local(
        rig.viewer.world(),
        SHOP_SCREEN,
        manifold_ui_protocol::ScreenSubjectWire::Me,
    )
    .expect("the shop's screen opens on the player's machine");
    rig
}

impl Rig {
    /// `n` ticks, each with a frame on the player's machine after it.
    fn step(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [], &mut [&mut self.viewer], 1)
                .unwrap();
            self.viewer.frame(DT);
        }
    }

    /// What the shop's screen shows: each label's text, each button's label with
    /// whether it may be pressed.
    fn shown(&self) -> Vec<(String, Option<bool>)> {
        self.viewer
            .screen_parts(SHOP_SCREEN)
            .into_iter()
            .map(|p| match p {
                ScreenPart::Label(t) => (t.to_string(), None),
                ScreenPart::Button { label, enabled, .. } => (label.to_string(), Some(enabled)),
            })
            .collect()
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

fn label(t: &str) -> (String, Option<bool>) {
    (t.to_string(), None)
}

fn button(t: &str, enabled: bool) -> (String, Option<bool>) {
    (t.to_string(), Some(enabled))
}

/// D8: a row for each offer, in the list's order, each showing its struct's fields.
#[test]
fn a_screen_repeats_a_row_per_synced_struct() {
    let mut r = rig();
    r.no_problems();
    let names: Vec<String> = r
        .shown()
        .into_iter()
        .filter(|(_, on)| on.is_some())
        .map(|(t, _)| t)
        .collect();
    assert_eq!(
        names,
        ["Pulser", "Capacitor", "Resistor"],
        "a row per offer"
    );
    r.server.shutdown().unwrap();
}

/// D7: 100 covers the pulser (50) and the resistor (80), not the capacitor (120);
/// the low-charge label is hidden.
#[test]
fn a_rows_button_is_greyed_by_a_comparison() {
    let mut r = rig();
    assert_eq!(
        r.shown(),
        [
            label("100"),
            button("Pulser", true),
            label("50"),
            button("Capacitor", false),
            label("120"),
            button("Resistor", true),
            label("80"),
        ]
    );
    r.server.shutdown().unwrap();
}

/// D7 and D8: a press sends the row's own kind; the shop buys it, and the screen
/// follows the charge down to 20, where every button is greyed and the low-charge
/// label shows. A greyed button can't be pressed.
#[test]
fn a_rows_press_asks_for_its_own_value() {
    let mut r = rig();
    assert!(
        !r.viewer.press(SHOP_SCREEN, "Capacitor"),
        "greyed: 100 is below 120"
    );
    assert!(r.viewer.press(SHOP_SCREEN, "Resistor"));
    r.step(10);
    r.no_problems();
    assert_eq!(
        support::first_int(&mut r.server, r.body, SHOP),
        1,
        "the shop bought one"
    );
    assert_eq!(
        support::first_int(&mut r.server, r.body, SHOP_OWNER),
        20,
        "the resistor's 80 came off the charge"
    );
    assert_eq!(
        r.shown(),
        [
            label("20"),
            button("Pulser", false),
            label("50"),
            button("Capacitor", false),
            label("120"),
            button("Resistor", false),
            label("80"),
            label("Out of charge"),
        ]
    );
    assert!(!r.viewer.press(SHOP_SCREEN, "Pulser"), "20 is below 50");
    r.server.shutdown().unwrap();
}
