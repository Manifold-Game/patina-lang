//! `sync(viewers)` [C4] and `sync(Party)` [M6]: a var shown to the players with a
//! screen open on its entity, or to the players who share a team of a kind. Against
//! Manifold's real host bundle; without an engine it fails
//! (`review_driver_support/engine.rs`).
//!
//! - Each is a part of its own, which the engine names by its audience:
//!   `<comp>--viewers`, and `<comp>--team-<16 hex digits of the kind's type id>`.
//! - A team kind is a component the data declares as one (`data/team_kinds/`); any
//!   other name in `sync(…)` names no audience (P0406).
//! - Client code reads neither (P0856), and an item has neither (P0406).
//! - A block's cell keeps a `sync(viewers)` record for its viewers; it has no team.

mod review_backend_support;

use review_backend_support::*;

/// `Party` is a team kind (`game:party`, the test assets' `team_kind`).
const PARTY: &str = "component Party {\n    var made = 0\n}\n";

fn hall(var: &str) -> String {
    format!(
        "{PARTY}\ncomponent Hall {{\n    {var}\n\n    on use(player: Player) {{\n        health -= 1\n    }}\n}}\n"
    )
}

/// The part suffix of the team kind keyed `key`.
fn team_part(key: &str) -> String {
    format!(
        "team-{:016x}",
        patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET)
    )
}

fn errors(src: &str) -> Vec<(&'static str, String)> {
    let backend = backend().expect("an engine");
    build(&backend, &[("mod.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn a_viewers_var_is_a_part_of_its_own() {
    let backend = backend().expect("an engine");
    let src = hall("sync(viewers) var health = 20\n    sync var shown = 0");
    let decls = declared(&backend, &linked(build(&backend, &[("mod.pta", &src)])));
    let viewers = format!("{:?}", schema_of(&decls, "hall--viewers"));
    assert!(viewers.contains("health"), "{viewers}");
    let public = format!("{:?}", schema_of(&decls, "hall--public"));
    assert!(!public.contains("health"), "{public}");
}

#[test]
fn a_team_kinds_var_is_named_by_the_kinds_type_id() {
    let backend = backend().expect("an engine");
    let src = hall("sync(Party) var health = 20");
    let decls = declared(&backend, &linked(build(&backend, &[("mod.pta", &src)])));
    let part = format!("hall--{}", team_part("game:party"));
    let schema = format!("{:?}", schema_of(&decls, &part));
    assert!(schema.contains("health"), "{schema}");
}

#[test]
fn a_name_that_is_no_team_kind_names_no_audience() {
    // A component the data doesn't declare a team kind.
    let got = errors(&format!(
        "component Crew {{\n    var made = 0\n}}\n\n{}",
        hall("sync(Crew) var health = 20").replace(PARTY, "")
    ));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0406");
    assert!(got[0].1.contains("game:crew"), "{}", got[0].1);
    // No component at all.
    let got = errors(&hall("sync(crowd) var health = 20"));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0406");
    assert!(got[0].1.contains("names no audience"), "{}", got[0].1);
}

#[test]
fn client_code_reads_neither() {
    for decl in [
        "sync(viewers) var health = 20",
        "sync(Party) var health = 20",
    ] {
        let src = format!(
            "{PARTY}\ncomponent Hall {{\n    {decl}\n}}\n\nclient component Badge {{\n    needs hall: Hall\n\n    on frame {{\n        let n = hall.health\n    }}\n}}\n"
        );
        let got = errors(&src);
        assert_eq!(got.len(), 1, "{decl}: {got:?}");
        assert_eq!(got[0].0, "P0856", "{decl}: {got:?}");
    }
}

#[test]
fn an_item_has_neither() {
    for decl in ["sync(viewers) var uses = 0", "sync(Party) var uses = 0"] {
        let src = format!("{PARTY}\nitem Torch {{\n    {decl}\n}}\n");
        let got = errors(&src);
        assert!(
            got.iter()
                .any(|(c, m)| *c == "P0406" && m.contains("an item")),
            "{decl}: {got:?}"
        );
    }
}

const LECTERN_DEF: &str = r#"Block(
    name: "game:lectern",
)"#;

/// A block's cell keeps a component whose vars are all `sync(viewers)` as a record
/// its viewers have; one with `sync(owner)` or `sync(Party)` vars isn't kept there.
#[test]
fn a_block_keeps_a_viewers_record_for_its_viewers() {
    let backend = backend().expect("an engine");
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read("lectern.block.ron", LECTERN_DEF).unwrap());
    let src = |decl: &str| {
        format!(
            "{PARTY}\ncomponent Page {{\n    {decl}\n\n    pub fn turn() {{\n        number += 1\n    }}\n}}\n\nblock Lectern {{\n    needs page: Page\n\n    on placed(by: Player?) {{\n        page.turn()\n    }}\n}}\n"
        )
    };
    let b = build_with(
        &backend,
        &[("mod.pta", &src("sync(viewers) var number = 0"))],
        a.clone(),
    );
    let linked = linked(b);
    let (path, text) = linked
        .data_files
        .iter()
        .find(|(p, _)| p.starts_with("data/block_components/"))
        .expect("the page's declaration");
    assert_eq!(path, "data/block_components/page--viewers.ron");
    assert!(text.contains("audience: Viewers"), "{text}");
    assert!(text.contains("replicate: ToAll"), "{text}");
    for decl in ["sync(owner) var number = 0", "sync(Party) var number = 0"] {
        let b = build_with(&backend, &[("mod.pta", &src(decl))], a.clone());
        let (code, message) = first_error(&b);
        assert_eq!(code, "P0456", "{decl}: {message}");
        assert!(
            message.contains("one record has one audience"),
            "{decl}: {message}"
        );
    }
}
