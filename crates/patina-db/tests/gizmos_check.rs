//! Rung 18: what a gizmo may do [E5] (`specs/rung-18.md`, 1.2, q6). It runs in the
//! editor's sandbox on the editing player's machine: it reads its component's
//! settings and its parts' places, draws, and ties handles where it draws them.
//! Fails without an engine.

mod review_sema_support;

use review_sema_support::*;

/// `src`, a gizmo for script 1's hinge, built beside it.
fn with_hinge(src: &str) -> Out {
    let hinge = read("examples/scripts/01-door/hinge.pta");
    build(&[("scripts/hinge.pta", &hinge), ("scripts/g.pta", src)]).expect("an engine")
}

#[test]
fn the_ladders_gizmo_builds() {
    let gizmo = read("examples/scripts/10-scatter-brush/hinge_gizmo.pta");
    let o = with_hinge(&gizmo);
    o.clean();
    // No member of it is "not available on this host" any more.
    let warned: Vec<_> = o
        .build
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0905" || d.code == "P0956")
        .map(|d| d.message.clone())
        .collect();
    assert!(warned.is_empty(), "{warned:#?}");
}

#[test]
fn a_gizmo_reads_no_var() {
    let o = with_hinge(
        "gizmo for Hinge {
    on draw(selected: bool) {
        if open {
            draw.label(\"open\", at: pivot.position)
        }
    }
}
",
    );
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0959", 3, "open"));
    assert!(e.message.contains("`open` is state"), "{}", e.message);
}

#[test]
fn a_gizmo_reads_no_asset_setting() {
    let o = with_hinge(
        "gizmo for Hinge {
    on draw(selected: bool) {
        let creak = sound
        draw.label(\"a door\", at: pivot.position)
    }
}
",
    );
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0969", 3, "sound"));
}

#[test]
fn a_handle_is_tied_where_it_is_drawn() {
    let o = with_hinge(
        "gizmo for Hinge {
    on draw(selected: bool) {
        let at = pivot.position
        let arc = handle.arc(around: at, axis: .up, from: 0deg, to: open_angle, radius: 1m)
        arc.drag(sets: open_angle, snap: 15deg)
    }
}
",
    );
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0968", 5));
}

#[test]
fn a_gizmo_calls_only_what_the_sandbox_has() {
    let o = with_hinge(
        "gizmo for Hinge {
    on draw(selected: bool) {
        draw.label(\"here\", at: entity.position)
    }
}
",
    );
    let codes = o.codes();
    assert_eq!(codes.first(), Some(&"P0958"), "{:#?}", o.errors());
}

#[test]
fn s3_still_says_state_once() {
    let s3 = read("examples/scripts/10-scatter-brush/mistakes/s3.pta");
    let o = with_hinge(&s3);
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0948", 8, "open"));
}
