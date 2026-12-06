//! Review finding R1 (call H): a part's persist version rises whenever what the
//! engine is told of its fields changes, an enum's cases and a struct's fields
//! included, and never otherwise. The engine refuses a changed schema at an unchanged
//! version, on reload and when it opens a saved world.
//!
//! D09: the version rises at a release (`Session::publish`). A development save of a
//! shape no release had declares a draft of the next version, the same draft through
//! the session's saves, and the ledger is not changed.

mod review_driver_support;

use std::collections::BTreeMap;

use patina_manifold::package::ShapeLedger;
use patina_sema::Assets;
use review_driver_support::{Session, backend, edit, scripts, session_of};

type Files = BTreeMap<String, String>;

/// The newest row of `part`: its version and the rest of its line.
fn newest(ledger: &ShapeLedger, part: &str) -> (u16, String) {
    ledger
        .text()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.splitn(3, ' ');
            (it.next()? == part).then_some(())?;
            Some((
                it.next()?.parse().ok()?,
                it.next().unwrap_or("").to_string(),
            ))
        })
        .max_by_key(|(v, _)| *v)
        .unwrap_or_else(|| panic!("no row for {part} in:\n{}", ledger.text()))
}

fn versions(ledger: &ShapeLedger) -> BTreeMap<String, u16> {
    let mut out = BTreeMap::new();
    for l in ledger.text().lines().filter(|l| !l.starts_with('#')) {
        let mut it = l.splitn(3, ' ');
        if let (Some(p), Some(Ok(v))) = (it.next(), it.next().map(str::parse::<u16>)) {
            let e = out.entry(p.to_string()).or_insert(v);
            *e = (*e).max(v);
        }
    }
    out
}

fn inline(text: &str) -> Files {
    [("scripts/counter.pta".to_string(), text.to_string())].into()
}

/// Publish `files`: a release, which the ledger records.
fn linked(s: &mut Session, files: &Files) {
    let b = s.publish(files);
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
}

/// The version a build declares for `part`, and whether it is a draft.
fn declared(b: &patina_db::Build, part: &str) -> (u16, bool) {
    let linked = b.linked.as_ref().expect("the build links");
    let shape = patina_db::ReloadShape::from_component(&linked.component)
        .expect("the component carries its shape");
    let p = &shape.parts[part];
    (p.version.expect("format 2 gives a version"), p.draft)
}

/// D09: through a session of saves a part whose shape moves declares one draft, the
/// version after its release's, and the ledger is not changed; back at the
/// release's shape it is the release; a publish records the draft, and declares it
/// released.
#[test]
fn d09_a_sessions_saves_share_one_draft_and_a_publish_records_it() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    linked(&mut s, &inline(PAIR));
    let released = s.ledger.text();
    let wider = PAIR.replace("    y: int = 0\n", "    y: int = 0\n    z: float = 0.0\n");
    let b = s.save(&inline(&wider));
    assert_eq!(declared(&b, "counter--public"), (2, true));
    assert_eq!(b.drafts, ["counter--public"]);
    let other = wider.replace("    z: float = 0.0\n", "    z: int = 0\n");
    let b = s.save(&inline(&other));
    assert_eq!(declared(&b, "counter--public"), (2, true), "the same draft");
    assert_eq!(declared(&b, "counter"), (1, false), "an unchanged part");
    assert_eq!(s.ledger.text(), released);
    let b = s.save(&inline(PAIR));
    assert_eq!(declared(&b, "counter--public"), (1, false));
    assert!(b.drafts.is_empty());
    let b = s.publish(&inline(&other));
    assert_eq!(declared(&b, "counter--public"), (2, false));
    assert_eq!(
        newest(&s.ledger, "counter--public"),
        (
            2,
            "clicks:int,pair:Pair? I64;Option(Record(x:I64|y:I64|z:I64))".into()
        )
    );
    let b = s.save(&inline(&wider));
    assert_eq!(declared(&b, "counter--public"), (3, true));
}

#[test]
fn an_enum_that_gains_a_case_raises_its_parts_version() {
    let Some(backend) = backend() else { return };
    // On the base packs its `mod.toml` names (ladder-on-base 2).
    let mut s = session_of(&backend, "patina-koth");
    let koth = scripts("patina-koth");
    linked(&mut s, &koth);
    let before = versions(&s.ledger);
    assert_eq!(
        newest(&s.ledger, "king_of_the_hill--public"),
        (
            1,
            "phase:Phase,time_left:time Enum(waiting|countdown|playing|results);F64".into()
        ),
        "the row says what is declared"
    );
    let file = "scripts/king_of_the_hill.pta";
    let more = edit(
        &edit(
            &koth,
            file,
            "enum Phase { waiting, countdown, playing, results }",
            "enum Phase { waiting, countdown, playing, overtime, results }",
        ),
        file,
        "            .playing   => sides.balance()             // puts them on the smaller side\n",
        "            .playing   => sides.balance()\n            .overtime  => player.tell(\"Overtime.\")\n",
    );
    linked(&mut s, &more);
    let after = versions(&s.ledger);
    assert_eq!(after["king_of_the_hill--public"], 2, "{}", s.ledger.text());
    for (part, v) in &before {
        if part != "king_of_the_hill--public" {
            assert_eq!(after[part], *v, "{part} did not change");
        }
    }
}

const PAIR: &str = "struct Pair {
    x: int = 0
    y: int = 0
}

component Counter {
    sync var clicks = 0
    sync var pair: Pair? = none

    on use(by: Player) {
        clicks += 1
    }
}
";

#[test]
fn a_struct_that_gains_a_field_raises_its_parts_version() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    linked(&mut s, &inline(PAIR));
    assert_eq!(newest(&s.ledger, "counter--public").0, 1);
    let wider = PAIR.replace("    y: int = 0\n", "    y: int = 0\n    z: float = 0.0\n");
    linked(&mut s, &inline(&wider));
    assert_eq!(
        newest(&s.ledger, "counter--public").0,
        2,
        "{}",
        s.ledger.text()
    );
    // A field's type too.
    let other = wider.replace("    z: float = 0.0\n", "    z: int = 0\n");
    linked(&mut s, &inline(&other));
    assert_eq!(newest(&s.ledger, "counter--public").0, 3);
}

const MODE: &str = "enum Mode { a, b }

component Counter {
    sync var clicks = 0
    sync var mode: Mode? = none

    on use(by: Player) {
        clicks += 1
    }
}
";

#[test]
fn an_optional_enums_cases_reordered_raise_its_parts_version() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    linked(&mut s, &inline(MODE));
    assert_eq!(
        newest(&s.ledger, "counter--public"),
        (1, "clicks:int,mode:Mode? I64;Option(Enum(a|b))".into())
    );
    linked(&mut s, &inline(&MODE.replace("{ a, b }", "{ b, a }")));
    assert_eq!(newest(&s.ledger, "counter--public").0, 2);
}

#[test]
fn an_edit_that_changes_no_field_keeps_every_version() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    linked(&mut s, &inline(MODE));
    let before = s.ledger.text();
    // A body, a comment, a start value, an enum nothing saved is of.
    for edited in [
        MODE.replace("clicks += 1", "clicks += 2"),
        MODE.replace("enum Mode", "// modes\nenum Mode"),
        MODE.replace("sync var clicks = 0", "sync var clicks = 5"),
        MODE.replace(
            "enum Mode { a, b }",
            "enum Mode { a, b }\nenum Other { x, y }",
        ),
    ] {
        linked(&mut s, &inline(&edited));
        assert_eq!(s.ledger.text(), before);
    }
}

#[test]
fn a_row_from_before_kinds_were_recorded_is_adopted_without_a_new_version() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    s.ledger = ShapeLedger::parse("counter 1 \ncounter--public 1 clicks:int,pair:Pair?\n").unwrap();
    linked(&mut s, &inline(PAIR));
    assert_eq!(
        newest(&s.ledger, "counter--public"),
        (
            1,
            "clicks:int,pair:Pair? I64;Option(Record(x:I64|y:I64))".into()
        ),
        "{}",
        s.ledger.text()
    );
    assert_eq!(newest(&s.ledger, "counter"), (1, " -".into()));
    // From here a struct's fields count.
    linked(
        &mut s,
        &inline(&PAIR.replace("    y: int = 0\n", "    y: int = 0\n    z: int = 0\n")),
    );
    assert_eq!(newest(&s.ledger, "counter--public").0, 2);
}

/// D09: a row from before kinds were recorded is the release of the kinds the
/// session first builds it with, which a build no longer writes into the ledger. A
/// later save that changes only kinds (a struct's fields, under one name) is a draft.
#[test]
fn d09_a_row_without_kinds_is_read_once_a_session_and_a_change_of_kinds_is_a_draft() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    s.ledger = ShapeLedger::parse("counter 1 \ncounter--public 1 clicks:int,pair:Pair?\n").unwrap();
    let before = s.ledger.text();
    let b = s.save(&inline(PAIR));
    assert_eq!(declared(&b, "counter--public"), (1, false), "the release");
    let wider = PAIR.replace("    y: int = 0\n", "    y: int = 0\n    z: int = 0\n");
    let b = s.save(&inline(&wider));
    assert_eq!(
        declared(&b, "counter--public"),
        (2, true),
        "a struct's field more"
    );
    let b = s.save(&inline(PAIR));
    assert_eq!(
        declared(&b, "counter--public"),
        (1, false),
        "back to the release"
    );
    assert_eq!(s.ledger.text(), before);
}

#[test]
fn a_row_from_when_an_optional_enum_was_declared_as_a_number_is_not_adopted() {
    // Until this review an `Enum?` var was declared `I64`; it is `Option(Enum)` now,
    // so a part with one has another schema than the row's compiler gave it.
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    s.ledger = ShapeLedger::parse("counter 1 \ncounter--public 1 clicks:int,mode:Mode?\n").unwrap();
    linked(&mut s, &inline(MODE));
    assert_eq!(
        newest(&s.ledger, "counter--public").0,
        2,
        "{}",
        s.ledger.text()
    );
    assert_eq!(newest(&s.ledger, "counter").0, 1);
}

const NICHES: &str = "component Counter {
    sync var clicks = 0
    sync var t: Task? = none
    var held: Task? = none

    on use(other) {
        clicks += 1
    }
}
";

/// R9-4: a synced `Task?` is the engine's `Option` now, where a release before it
/// declared the task's value alone: a row that says so is another schema, and the
/// part is the next version. The server's `Task?` is declared as it was, and keeps
/// its version.
#[test]
fn a_synced_optional_of_a_niche_declared_by_its_value_before_raises_its_version() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    s.ledger = ShapeLedger::parse(
        "counter 1 held:Task? I64
counter--public 1 clicks:int,t:Task? I64;I64
",
    )
    .unwrap();
    let b = s.save(&inline(NICHES));
    assert_eq!(
        declared(&b, "counter--public"),
        (2, true),
        "a draft of the next"
    );
    assert_eq!(
        declared(&b, "counter"),
        (1, false),
        "the server's, as released"
    );
    linked(&mut s, &inline(NICHES));
    assert_eq!(
        newest(&s.ledger, "counter--public"),
        (2, "clicks:int,t:Task? I64;Option(I64)".into())
    );
}

/// R9-4: a row from before kinds were recorded, of a part whose synced `Task?` the
/// compiler that wrote it declared by its value, is not adopted; the server's part,
/// declared as it was, is.
#[test]
fn a_row_from_when_a_synced_optional_of_a_niche_was_its_value_is_not_adopted() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    s.ledger = ShapeLedger::parse(
        "counter 1 held:Task?
counter--public 1 clicks:int,t:Task?
",
    )
    .unwrap();
    let b = s.save(&inline(NICHES));
    assert_eq!(declared(&b, "counter--public"), (2, true));
    assert_eq!(declared(&b, "counter"), (1, false));
}
