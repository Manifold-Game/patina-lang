//! A labelled argument binds by its label, the first included, so a call may leave
//! out any parameter with a default [D61.5] (independent audit, 2026-12-05, finding
//! 5). Without an engine each test passes without building.

mod review_sema_support;
use review_sema_support::{alone, build};

#[test]
fn a_labelled_first_argument_binds_by_its_label() {
    let Some(o) = build(&[(
        "scripts/gate.pta",
        "component Gate {
    var n = 0

    fn reset(hard: bool = false, to: int = 0) {
        if hard {
            n = to
        }
        n = to
    }

    on use(by: Player) {
        reset()
        reset(true)
        reset(to: 3)
        reset(hard: true, to: 1)
    }
}
",
    )]) else {
        return;
    };
    o.clean();
}

/// A first argument whose label names no parameter is still the first parameter's,
/// and says so (P0314); a parameter with no default left out is still needed
/// (P0313); labels out of order are P0316.
#[test]
fn what_a_labelled_first_argument_still_refuses() {
    let cases: [(&str, &str); 3] = [
        ("reset(soft: true)", "P0314"),
        ("move(to: 3)", "P0313"),
        ("reset(to: 3, hard: true)", "P0316"),
    ];
    for (call, code) in cases {
        let src = format!(
            "component Gate {{
    var n = 0

    fn reset(hard: bool = false, to: int = 0) {{
        n = to
    }}

    fn move(by: int, to: int = 0) {{
        n = by + to
    }}

    on use(p: Player) {{
        {call}
    }}
}}
"
        );
        let Some(o) = alone(&src) else { return };
        assert_eq!(o.codes(), [code], "{call}");
    }
}
