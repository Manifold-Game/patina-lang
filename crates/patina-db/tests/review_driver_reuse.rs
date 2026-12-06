//! Review findings R2 and R10: a save rebuilt by a database that has built before
//! (`patina watch`) gives exactly what a fresh build of the same files gives: the same
//! diagnostics and the same component, byte for byte. One row per kind of edit: each
//! changes something a body other than the edited one reads.
//!
//! Every session here also runs with the database's own check on (`set_verify`), which
//! recomputes each reused result and reports a difference as `P0991`.

mod review_driver_support;

use std::collections::BTreeMap;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::Assets;
use review_driver_support::{Session, assets, backend, edit, scripts};

type Files = BTreeMap<String, String>;

/// A save's outcome as a test compares it: its diagnostics as printed (the reload
/// check's aside: a fresh build has no running game to compare with) and its
/// component.
fn outcome(s: &Session, b: &Build) -> (Vec<String>, Option<Vec<u8>>) {
    let diags = b
        .diagnostics
        .iter()
        .filter(|d| !d.code.starts_with("P097"))
        .map(|d| s.render(d))
        .collect();
    (diags, b.linked.as_ref().map(|l| l.component.clone()))
}

/// Save each of `steps` in one session; after each, a fresh database must build the
/// same files to the same outcome. Returns the last save's diagnostics.
fn agree(backend: &Arc<Backend>, mod_id: &str, assets: &Assets, steps: &[&Files]) -> Vec<String> {
    let mut watch = Session::new(backend, mod_id, assets.clone());
    watch.db.set_verify(true);
    let mut last = Vec::new();
    for (i, files) in steps.iter().enumerate() {
        let ledger = watch.ledger.clone();
        let b = watch.save(files);
        let (diags, component) = outcome(&watch, &b);
        let mut fresh = Session::new(backend, mod_id, assets.clone());
        fresh.ledger = ledger;
        let fb = fresh.save(files);
        let (fresh_diags, fresh_component) = outcome(&fresh, &fb);
        assert_eq!(
            diags, fresh_diags,
            "step {i}: the rebuild's diagnostics differ from a fresh build's"
        );
        assert!(
            component == fresh_component,
            "step {i}: the rebuild's component differs from a fresh build's ({} against {} bytes)",
            component.map_or(0, |c| c.len()),
            fresh_component.map_or(0, |c| c.len()),
        );
        last = diags;
    }
    last
}

fn inline(files: &[(&str, &str)]) -> Files {
    files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect()
}

#[test]
fn a_body_only_edit_agrees() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-door", "test-patina"]);
    let door = scripts("patina-door");
    let edited = edit(
        &door,
        "scripts/locked_door.pta",
        "\"It's locked.\"",
        "\"It is locked.\"",
    );
    let d = agree(&backend, "patina-door", &a, &[&door, &edited, &door]);
    assert!(d.is_empty(), "{d:#?}");
}

#[test]
fn r2_an_event_made_pub_reaches_the_bodies_that_emit_it() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-coin", "test-patina"]);
    let coin = scripts("patina-coin");
    let public = edit(
        &coin,
        "scripts/coin_purse.pta",
        "    event changed\n",
        "    pub event changed\n",
    );
    agree(&backend, "patina-coin", &a, &[&coin, &public, &coin]);
}

/// The door, its `toggle` failing with `JamA` and its callers handling that.
fn door_that_jams() -> Files {
    let door = scripts("patina-door");
    let door = edit(
        &door,
        "scripts/hinge.pta",
        "component Hinge {",
        "enum JamA { stuck, rusty }\nenum JamB { rusty, stuck }\n\ncomponent Hinge {",
    );
    let door = edit(
        &door,
        "scripts/hinge.pta",
        "    pub fn toggle() {\n        set_open(!open)\n",
        "    pub fn toggle() -> bool fails JamA {\n        if open { fail .stuck }\n        set_open(!open)\n        return true\n",
    );
    let door = edit(
        &door,
        "scripts/locked_door.pta",
        "        if player.inventory.has(key) {\n            hinge.toggle()\n",
        "        if player.inventory.has(key) {\n            match hinge.toggle() {\n                ok: bool => player.tell(\"Done.\")\n                .stuck => player.tell(\"It is stuck.\")\n                .rusty => player.tell(\"It is rusty.\")\n            }\n",
    );
    edit(
        &door,
        "scripts/locked_door.pta",
        "        if other.has_tag(@test:tag/opens_doors) {\n            hinge.toggle()\n",
        "        if other.has_tag(@test:tag/opens_doors) {\n            let done = hinge.toggle() ?? false\n",
    )
}

#[test]
fn r2_another_enum_in_fails_reaches_the_callers() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-door", "test-patina"]);
    let jams = door_that_jams();
    // The same cases in another order: the callers' arms must follow.
    let swapped = edit(
        &jams,
        "scripts/hinge.pta",
        "-> bool fails JamA {",
        "-> bool fails JamB {",
    );
    let d = agree(&backend, "patina-door", &a, &[&jams, &swapped, &jams]);
    assert!(d.is_empty(), "{d:#?}");
}

#[test]
fn r2_fails_added_reaches_the_callers() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-door", "test-patina"]);
    let door = scripts("patina-door");
    let with_enum = edit(
        &door,
        "scripts/hinge.pta",
        "component Hinge {",
        "enum Jam { stuck }\n\ncomponent Hinge {",
    );
    let fails = edit(
        &with_enum,
        "scripts/hinge.pta",
        "    pub fn toggle() {\n        set_open(!open)\n",
        "    pub fn toggle() fails Jam {\n        if open { fail .stuck }\n        set_open(!open)\n",
    );
    let d = agree(&backend, "patina-door", &a, &[&door, &with_enum, &fails]);
    // The callers, untouched, must be told: not "a compiler bug".
    assert_eq!(d.len(), 2, "{d:#?}");
    assert!(d.iter().all(|d| d.starts_with("error[P0703]")), "{d:#?}");
}

#[test]
fn r2_fails_removed_reaches_the_callers() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-coin", "test-patina"]);
    let coin = scripts("patina-coin");
    let sure = edit(
        &coin,
        "scripts/coin_purse.pta",
        "    pub fn withdraw(amount: int) -> Coins fails AmountError {\n        let taken = try balance.split(amount)    // .not_enough, or .busy\n",
        "    pub fn withdraw(amount: int) -> Coins {\n        let taken = balance.split(amount) ?? Coins.mint(0, reason: \"none\")\n",
    );
    let d = agree(&backend, "patina-coin", &a, &[&coin, &sure]);
    assert!(
        d.iter().any(|d| d.starts_with("error[P0903]")),
        "the well's `match` is told: {d:#?}"
    );
    assert!(d.iter().all(|d| !d.contains("P0990")), "{d:#?}");
}

const PEEK: &str = "client component Peek {
    needs log: DoorLog

    on use(by: Player) {
        let n = log.openings
        if by == me {
            by.tell(\"{n}\")
        }
    }
}
";

#[test]
fn r2_the_word_client_deleted_reaches_the_components_bodies() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-door", "test-patina"]);
    let door = scripts("patina-door");
    let mut client = door.clone();
    client.insert("scripts/peek.pta".into(), PEEK.into());
    let server = edit(
        &client,
        "scripts/peek.pta",
        "client component Peek {",
        "component Peek {",
    );
    let d = agree(&backend, "patina-door", &a, &[&door, &client, &server]);
    // Server code has no `me`: the save writes nothing.
    assert!(d.iter().any(|d| d.starts_with("error[")), "{d:#?}");
}

#[test]
fn r2_a_trait_function_that_starts_to_fail_reaches_its_callers() {
    let Some(backend) = backend() else { return };
    let before = inline(&[(
        "scripts/k.pta",
        "enum Oops { bad }
trait Risky {
    fn go(n: int) -> int
}
struct Sure: Risky {
    x: int
    fn go(n: int) -> int { return n }
}
component K {
    var n = 0
    on use(by: Player) {
        n = Sure(x: 1).go(1)
    }
}
",
    )]);
    let after = edit(
        &edit(
            &before,
            "scripts/k.pta",
            "    fn go(n: int) -> int\n",
            "    fn go(n: int) -> int fails Oops\n",
        ),
        "scripts/k.pta",
        "    fn go(n: int) -> int { return n }",
        "    fn go(n: int) -> int fails Oops { return n }",
    );
    let d = agree(&backend, "k", &Assets::default(), &[&before, &after]);
    assert!(d.iter().any(|d| d.starts_with("error[P0703]")), "{d:#?}");
    agree(
        &backend,
        "k",
        &Assets::default(),
        &[&before, &after, &before],
    );
}

#[test]
fn r2_a_with_on_a_parameter_reaches_the_callers() {
    let Some(backend) = backend() else { return };
    let before = inline(&[
        (
            "scripts/bank.pta",
            "component Purse {
    sync var coins = 0
    pub fn add() { coins += 1 }
}
component Bank {
    var paid = 0
    pub fn pay(p: Player) {
        paid += 1
    }
}
",
        ),
        (
            "scripts/till.pta",
            "component Till {
    needs bank: Bank
    on use(by: Player) {
        bank.pay(by)
    }
}
",
        ),
    ]);
    let after = edit(
        &before,
        "scripts/bank.pta",
        "    pub fn pay(p: Player) {\n        paid += 1\n",
        "    pub fn pay(p: Player with Purse) {\n        p.Purse.add()\n",
    );
    agree(
        &backend,
        "bank",
        &Assets::default(),
        &[&before, &after, &before],
    );
}

#[test]
fn a_label_on_another_components_function_follows_it_when_it_moves() {
    let Some(backend) = backend() else { return };
    let before = inline(&[
        (
            "scripts/a.pta",
            "component Safe {
    var n = 0
    fn hidden() {
        n += 1
    }
}
",
        ),
        (
            "scripts/b.pta",
            "component Thief {
    needs safe: Safe
    on use(by: Player) {
        safe.hidden()
    }
}
",
        ),
    ]);
    // The private function moves down two lines; the caller's file is untouched.
    let after = edit(
        &before,
        "scripts/a.pta",
        "component Safe {",
        "// A safe.
// Nobody else opens it.
component Safe {",
    );
    let d = agree(
        &backend,
        "safe",
        &Assets::default(),
        &[&before, &after, &before],
    );
    // The note names the other file, and the line there (D61).
    assert!(
        d.iter().any(|d| d.starts_with("error[P0214]")
            && d.contains("= note: declared here (scripts/a.pta:3)")),
        "{d:#?}"
    );
}

#[test]
fn a_label_on_a_setting_follows_it_when_the_body_moves() {
    let Some(backend) = backend() else { return };
    let before = inline(&[(
        "scripts/c.pta",
        "component Gate {
    let limit: int = 5
    var n = 0
    on use(by: Player) {
        limit = 6
    }
}
",
    )]);
    // The setting's name moves and its default does not; then the body moves and
    // the setting does not.
    let name_moved = edit(
        &before,
        "scripts/c.pta",
        "let limit: int = 5",
        "let limit:int  = 5",
    );
    let body_moved = edit(
        &before,
        "scripts/c.pta",
        "    var n = 0
",
        "    var n = 0

",
    );
    let d = agree(
        &backend,
        "gate",
        &Assets::default(),
        &[&before, &name_moved, &before, &body_moved],
    );
    assert!(d.iter().any(|d| d.starts_with("error[P0323]")), "{d:#?}");
}

#[test]
fn r2_signature_edits_of_each_other_kind_agree() {
    let Some(backend) = backend() else { return };
    let a = assets(&["patina-door", "test-patina"]);
    let door = scripts("patina-door");
    let hinge = "scripts/hinge.pta";
    let rows: Vec<(&str, Files)> = vec![
        (
            "a setting's tooltip",
            edit(
                &door,
                hinge,
                "// a dropdown of the model's parts",
                "// which part turns",
            ),
        ),
        (
            "a setting's default",
            edit(
                &door,
                hinge,
                "let open_angle = 90deg",
                "let open_angle = 80deg",
            ),
        ),
        (
            "a var's start",
            edit(&door, hinge, "var open = false", "var open = true"),
        ),
        (
            "a var's audience",
            edit(
                &door,
                hinge,
                "    var open = false",
                "    sync var open = false",
            ),
        ),
        (
            "a var's old name",
            edit(
                &door,
                hinge,
                "var open = false",
                "var open = false was ajar",
            ),
        ),
        (
            "a function made private",
            edit(&door, hinge, "pub fn toggle()", "fn toggle()"),
        ),
        (
            "a function's parameter renamed",
            edit(
                &edit(
                    &door,
                    hinge,
                    "set_open(opening: bool)",
                    "set_open(wide: bool)",
                ),
                hinge,
                "open = opening",
                "open = wide",
            ),
        ),
        (
            "an event removed",
            edit(
                &edit(&door, hinge, "    event closed\n", ""),
                hinge,
                "if open { emit opened } else { emit closed }",
                "if open { emit opened }",
            ),
        ),
        (
            "an enum the mod declares",
            edit(
                &door,
                hinge,
                "component Hinge {",
                "enum Swing { slow, fast }\n\ncomponent Hinge {",
            ),
        ),
        (
            "a line added above every body",
            edit(
                &door,
                hinge,
                "component Hinge {",
                "// Turns a door.\ncomponent Hinge {",
            ),
        ),
    ];
    for (what, edited) in &rows {
        eprintln!("row: {what}");
        agree(&backend, "patina-door", &a, &[&door, edited, &door]);
    }
}

#[test]
fn r10_a_line_break_moved_inside_a_body_reaches_its_lines() {
    let Some(backend) = backend() else { return };
    let counter = scripts("patina-counter");
    // Every token keeps its byte offset; the statements below move down a line.
    let moved = edit(
        &counter,
        "scripts/counter.pta",
        "clicks += 1\n        let lap",
        "clicks += 1\n\n       let lap",
    );
    let d = agree(
        &backend,
        "patina-counter",
        &Assets::default(),
        &[&counter, &moved],
    );
    assert!(d.is_empty(), "{d:#?}");
}

#[test]
fn the_check_on_reuse_runs_and_is_quiet_when_nothing_is_stale() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_verify(true);
    let counter = scripts("patina-counter");
    for (p, t) in &counter {
        db.set_file(p, t.clone());
    }
    let first = db.build("patina-counter", &Default::default());
    assert!(first.linked.is_some(), "{:?}", first.diagnostics);
    // The same inputs again: the ledger as it was (a build doesn't change it, D09).
    let again = db.build("patina-counter", &Default::default());
    assert_eq!(again.stats.checked, 0, "everything is reused");
    assert_eq!(again.stats.lowered, 0);
    assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
    assert_eq!(
        again.linked.unwrap().component,
        first.linked.unwrap().component
    );
}
