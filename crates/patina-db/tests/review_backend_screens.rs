//! The screen checks read a `.ui.ron` file as RON (review finding BK10): a binding
//! in a comment is not a binding, and one written with other spacing is still
//! checked. No engine is needed.

use patina_manifold::screens;
use patina_sema::Assets;

const COUNTER: &str = "component Counter {
    sync var clicks = 0
    var secret = 0
    on use(other) { clicks += 1 }
}
";

fn screen_errors(ui: &str) -> Vec<(&'static str, String)> {
    let t = manifold_front().typed(COUNTER, &Assets::default());
    screens::check("ui.ron", ui, "game", &t.components, &|_| None)
        .into_iter()
        .map(|d| {
            (
                d.code,
                ui[d.range.start as usize..d.range.end as usize].to_string(),
            )
        })
        .collect()
}

/// BK10: a binding in a comment blocked the build, and one written with other
/// spacing was not checked at all.
#[test]
fn bk10_screen_bindings_are_read_as_ron() {
    // A commented-out binding is not a binding.
    assert_eq!(
        screen_errors(
            "// Old: Bind(\"e/game:counter.gone\")
/* binding: \"all(game:nothere, first: 1)\" */
Label(text: Bind(\"e/game:counter.clicks\"))"
        ),
        []
    );
    // Any spacing is checked.
    assert_eq!(
        screen_errors(
            "Column(children: [
    ForEach(binding:\"all(game:nothere, first: 8)\", item_var: \"e\",
        template: Label(text: Bind( \"e/game:counter.clocks\" ))),
    Label(text: Bind
        (\"e/game:counter.secret\")),
    Label(source :\"e/game:counter.gone\"),
])"
        ),
        [
            ("P0601", "all(game:nothere, first: 8)".to_string()),
            ("P0602", "e/game:counter.clocks".to_string()),
            ("P0603", "e/game:counter.secret".to_string()),
            ("P0602", "e/game:counter.gone".to_string()),
        ]
    );
    // Text that only looks like a binding is not one.
    assert_eq!(
        screen_errors("Label(text: \"say Bind(\\\"e/game:counter.gone\\\") aloud\")"),
        []
    );
}

/// The interpreter's front end over Manifold's prelude with no host's fail codes
/// (`Fail`'s one case `other`).
fn manifold_front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}
