//! Manifold's rules for its kinds' declarations, as the core reads them
//! (`patina_manifold::dialect::declarations`): what a block, an item, a brush and a
//! component may declare and hear. The core reads every kind alike; these are the
//! rules only Manifold's kinds have.

use patina_manifold::dialect::ManifoldDialect;
use patina_sema::{Assets, Diagnostic, HostPrelude, ItemCx, file_items};
use patina_syntax::parse_file;

/// A test prelude in Manifold's words: an event a component hears, and one an item
/// hears by its short name.
fn prelude() -> HostPrelude {
    let surface = patina_sema::surface::SurfaceProfile::parse(patina_manifold::SURFACE)
        .expect("Manifold's surface profile reads");
    let (p, diags) = patina_sema::prelude::read(
        "host event use(user: Entity) = \"Entity.interacted\"\n\
         host event Item.equipped(holder: Entity) = \"Item.equipped\"\n",
        &surface,
    );
    assert!(diags.is_empty(), "{diags:?}");
    p
}

/// What reading `src`'s declarations says, with Manifold's rules.
fn items(src: &str) -> Vec<Diagnostic> {
    let parse = parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let p = prelude();
    let assets = Assets::default();
    file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src,
            amounts: &[],
            file: "",
            dialect: &ManifoldDialect,
        },
    )
    .diagnostics
}

/// The text a diagnostic points at.
fn at<'a>(src: &'a str, d: &Diagnostic) -> &'a str {
    &src[d.range.start as usize..d.range.end as usize]
}

#[test]
fn a_block_is_typed_from_its_definition() {
    // Moved from `patina-sema/tests/check.rs` with the rule: a block is read as a
    // component is, and typed from its definition [B2]: a mod with none for it is told
    // where its blocks are listed.
    let src = "block Nightbloom {\n    on every 8min {\n        return\n    }\n}\n";
    let d = items(src);
    assert_eq!(d[0].code, "P0453", "{d:?}");
    assert_eq!(
        d[0].message,
        "there is no block `nightbloom` in this mod's definitions (data/declarations/blocks.ron)"
    );
    assert_eq!(at(src, &d[0]), "Nightbloom");
}

#[test]
fn a_components_timer_runs_exactly() {
    // Moved from `patina-sema/tests/check.rs` with the rule: `~` and `chance:` are a
    // block's timers' [B4]; a component's run exactly [T5].
    for (src, text) in [
        (
            "component C {\n    on every ~8min {\n        return\n    }\n}\n",
            "~",
        ),
        (
            "component C {\n    on every 20t, chance: 0.05 {\n        return\n    }\n}\n",
            ", chance: 0.05",
        ),
    ] {
        let d = items(src);
        assert_eq!(d[0].code, "P0451", "{src}");
        assert_eq!(
            d[0].message,
            "a component's `on every` runs exactly: `~` and `chance:` are for a block's timers"
        );
        assert_eq!(at(src, &d[0]), text);
    }
}

#[test]
fn a_block_has_no_tick_and_no_var() {
    let src = "block Nightbloom {\n    var grown = 0\n\n    on tick {\n        return\n    }\n}\n";
    let d = items(src);
    let codes: Vec<&str> = d.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"P0455"), "{d:?}");
    let tick = d.iter().find(|d| d.code == "P0475").expect("P0475");
    assert_eq!(
        tick.message,
        "a block has no `on tick`: its timers run at an interval the engine keeps"
    );
    assert_eq!(at(src, tick), "tick");
}

#[test]
fn an_item_hears_its_own_events() {
    let src = "item Lantern: Carried {\n    on equipped(holder: Entity) {\n        return\n    }\n\n    on use(user: Entity) {\n        return\n    }\n}\n";
    let d = items(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].code, "P0873");
    assert_eq!(
        d[0].message,
        "an item hears only its own events: `on use` is not one"
    );
}

#[test]
fn editor_code_hears_its_own_event_and_keeps_nothing() {
    let src = "brush Strata {\n    var count = 0\n\n    on use(user: Entity) {\n        return\n    }\n}\n";
    let d = items(src);
    let codes: Vec<&str> = d.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["P0940", "P0941"], "{d:?}");
    assert_eq!(d[1].message, "a brush hears only `on stroke`");
    // `stroke` is the brush's alone.
    let src = "component C {\n    on stroke {\n        return\n    }\n}\n";
    let d = items(src);
    assert_eq!(d[0].code, "P0942", "{d:?}");
}
