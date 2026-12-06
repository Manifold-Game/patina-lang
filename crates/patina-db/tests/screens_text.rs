//! screens-text-1 (`specs/screens-text-1.md`). Against Manifold's real host bundle;
//! without an engine it fails (`review_driver_support/engine.rs`).
//!
//! - I1: a screen about a block opens for a player from that block's own code
//!   (`player.open_screen(@s, on: block)`); anywhere else it is P0869. Its document's
//!   `Block(with:)` names a component the mod's blocks need, by the engine's key, and
//!   its `subject/…` bindings are checked against that component's vars.

mod review_backend_support;

use review_backend_support::*;

const JAR_DEF: &str = r#"Block(
    name: "game:jar",
    traits: { "manifold:usable": true },
)"#;

/// A jar whose contents are kept on its cell; `open` is its use's line.
fn jar(open: &str) -> String {
    format!(
        "component Contents {{
    sync var fills = 0

    pub fn fill() {{
        fills += 1
    }}
}}

block Jar {{
    needs contents: Contents

    on use(player: Player) {{
        contents.fill()
        {open}
    }}
}}
"
    )
}

/// A screen about the jar, showing `bound`, about `with`.
fn jar_screen(with: &str, bound: &str) -> String {
    format!(
        r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Jar"),
    subject: Block(with: "{with}"),
    root: Label(text: Bind("{bound}")),
))"#
    )
}

const KEY: &str = "game:contents--public";

/// A build of `src` beside the jar's definition and `screen`, its screens' subjects
/// as the driver reads them.
fn built(src: &str, screen: Option<&str>) -> patina_db::Build {
    let backend = backend().expect("an engine");
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read("jar.block.ron", JAR_DEF).unwrap());
    for (key, about) in [("game:jar", "block"), ("game:book", "me")] {
        a.add("screen", key);
        a.add("screen_subject", format!("{key}#{about}"));
    }
    db.set_assets(a);
    db.set_file("scripts/jar.pta", src.to_string());
    if let Some(s) = screen {
        db.set_screen("ui/screens/jar.ui.ron", s.to_string());
    }
    db.build(MOD, &Default::default())
}

/// The codes of a build's errors (each said, should a test fail).
fn errors(src: &str, screen: Option<&str>) -> Vec<&'static str> {
    built(src, screen)
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {} ({})", d.code, d.message, d.file);
            d.code
        })
        .collect()
}

#[test]
fn a_blocks_screen_opens_on_block_from_its_own_code() {
    let src = jar("player.open_screen(@game:jar, on: block)");
    let screen = jar_screen(KEY, &format!("subject/{KEY}.fills"));
    assert_eq!(errors(&src, Some(&screen)), Vec::<&str>::new());
    // It is `screens.open` about the run's block.
    let imports: Vec<String> = linked(built(&src, Some(&screen)))
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    assert!(
        imports
            .iter()
            .any(|i| i.contains("screens") && i.ends_with("#open")),
        "{imports:#?}"
    );
}

#[test]
fn a_blocks_screen_opened_anywhere_else_is_p0869() {
    for line in [
        // Not `on: block`.
        "player.open_screen(@game:jar)",
        "player.open_screen(@game:jar, on: player)",
        // For a team or the world: it opens for one player.
        "world.open_screen(@game:jar)",
    ] {
        assert_eq!(errors(&jar(line), None), ["P0869"], "{line}");
    }
    // A component's code has no block.
    let src = "component Stall {
    on use(player: Player) {
        player.open_screen(@game:jar, on: player)
    }
}
";
    assert_eq!(errors(src, None), ["P0869"]);
    // A screen about the player takes no `on:`, a block's no more than another.
    let got = errors(&jar("player.open_screen(@game:book, on: block)"), None);
    assert!(got.contains(&"P0867"), "{got:?}");
}

#[test]
fn a_blocks_screen_shows_a_component_its_blocks_need() {
    let src = jar("player.open_screen(@game:jar, on: block)");
    // `with:` names no block component of the mod.
    let screen = jar_screen("game:lid--public", &format!("subject/{KEY}.fills"));
    assert_eq!(errors(&src, Some(&screen)), ["P0601"]);
    // A var the component doesn't have.
    let screen = jar_screen(KEY, &format!("subject/{KEY}.spills"));
    assert_eq!(errors(&src, Some(&screen)), ["P0602"]);
    // A plain var is never sent: no screen shows it.
    let plain = src.replace("sync var fills", "var fills");
    let screen = jar_screen("game:contents", "subject/game:contents.fills");
    assert_eq!(errors(&plain, Some(&screen)), ["P0603"]);
}

#[test]
fn a_block_hears_its_screen_close() {
    // The engine sends a block screen's close to the block it was opened on (screens-text-1 E3).
    let src = jar("player.open_screen(@game:jar, on: block)").replace(
        "    on use(player: Player) {",
        "    on screen_closed(player: Player, screen: Screen) {\n        contents.fill()\n    }\n\n    on use(player: Player) {",
    );
    assert_eq!(errors(&src, None), Vec::<&str>::new());
    // A misspelt event is still refused.
    let typo = src.replace("on screen_closed(", "on screen_close(");
    assert!(!errors(&typo, None).is_empty());
}
