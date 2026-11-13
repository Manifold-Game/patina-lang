//! Review findings about predicted code (predicted.md's F4, F5, F7, F8, F11, F13; P4,
//! P5, P7, P8, P12b, P12c in the triage). Each case is a reviewer's probe, with the
//! example catalog's action in place of the grapple mod's.

mod review_sema_support;
use review_sema_support::{Out, probe};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn p7_a_synced_write_through_a_helper_inside_server_is_an_error() {
    // Written in the block itself it was P0834; through a function it built, and
    // the server would journal a write the player's machine never made.
    let Some(o) = probe(
        "component F05 {
    sync var casts = 0
    fn bump() { casts += 1 }
    fn bump_twice() {
        bump()
        bump()
    }
    predicted on press(@game:grapple) {
        server { bump() }
        server { bump_twice() }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0834", 9, "bump()".to_string()),
            ("P0834", 10, "bump_twice()".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "`bump` changes `casts`, which is synced, and the player's machine skips `server { }`, so the two machines would disagree about it (scripts/p.pta line 3)"
    );
    assert_eq!(
        e[1].message,
        "`bump_twice` calls `bump`, which changes `casts`, which is synced, and the player's machine skips `server { }`, so the two machines would disagree about it (scripts/p.pta line 3)"
    );
}

#[test]
fn p7_a_needed_component_s_synced_write_inside_server_is_an_error_too() {
    let Some(o) = probe(
        "component Ammo {
    sync var rounds = 6
    pub fn take() { rounds -= 1 }
}
component F05b {
    needs ammo: Ammo
    sync var shots = 0
    predicted on press(@game:grapple) {
        shots += 1
        server { ammo.take() }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [("P0834", 10, "ammo.take()".to_string())]);
}

#[test]
fn p7_a_helper_that_changes_only_plain_vars_is_fine_inside_server() {
    let Some(o) = probe(
        "component F05c {
    sync var casts = 0
    var total = 0
    fn count() { total += 1 }
    predicted on press(@game:grapple) {
        casts += 1
        server { count() }
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}
