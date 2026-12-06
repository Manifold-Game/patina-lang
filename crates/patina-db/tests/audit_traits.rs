//! A trait's own code is checked whether or not anything offers it, and its
//! functions can't wait, its defaults included [X3] (independent audit, 2026-12-05,
//! finding 7). Without an engine each test passes without building.

mod review_sema_support;
use review_sema_support::{Out, build};

fn said(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn a_traits_default_cant_wait_offered_or_not() {
    for offered in ["", "component Snail: Slow {\n    var n = 0\n}\n"] {
        let src = format!(
            "trait Slow {{
    fn go() {{
        wait 1s
    }}
}}
{offered}"
        );
        let Some(o) = build(&[("scripts/slow.pta", &src)]) else {
            return;
        };
        assert_eq!(said(&o), [("P0818", 3, "wait".to_string())], "{offered}");
        assert_eq!(
            o.errors()[0].message,
            "`go` is one of `Slow`'s functions, and a trait's function can't `wait`."
        );
    }
}

#[test]
fn a_default_nothing_offers_is_checked() {
    let Some(o) = build(&[(
        "scripts/slow.pta",
        "trait Slow {
    fn go() -> int {
        return \"x\"
    }
}
",
    )]) else {
        return;
    };
    assert_eq!(said(&o), [("P0301", 3, "\"x\"".to_string())]);
}

#[test]
fn a_traits_function_is_declared_once() {
    let Some(o) = build(&[(
        "scripts/slow.pta",
        "trait Slow {
    fn go()
    fn go()
}
",
    )]) else {
        return;
    };
    assert_eq!(said(&o), [("P0402", 3, "go".to_string())]);
}

/// A default that is right builds, offered or not, and an offered one still runs as
/// the offerer's own function.
#[test]
fn a_right_default_builds_offered_or_not() {
    let Some(o) = build(&[(
        "scripts/slow.pta",
        "trait Slow {
    fn go() -> int {
        return 1
    }
}

trait Quiet {
    fn hush() -> int => 2
}

component Snail: Slow {
    var n = 0

    on use(by: Player) {
        n = go()
    }
}
",
    )]) else {
        return;
    };
    o.clean();
}

/// A `with` names a `pub` trait only: the thing offering it is found on the entity,
/// any mod's, through the host, which a trait the mod keeps never reaches (finding
/// 14). The error says it is a trait that isn't `pub`, not that it is no component.
#[test]
fn a_with_naming_a_trait_that_isnt_pub_says_so() {
    for public in ["", "pub "] {
        let src = format!(
            "{public}trait Freezable {{
    fn freeze(length: time) acts
}}

component Pond: Freezable {{
    var frozen_for = 0s

    fn freeze(length: time) acts {{
        frozen_for = length
    }}
}}

component Staff {{
    on use(by: Player) {{
        let e: Entity = by
        if let x: Entity with Freezable = e {{
            x.Freezable.freeze(5s)
        }}
    }}
}}
"
        );
        let Some(o) = build(&[("scripts/main.pta", &src)]) else {
            return;
        };
        if public.is_empty() {
            let errors = o.errors();
            let e = errors.iter().find(|e| e.code == "P0210").expect("P0210");
            assert_eq!((e.line, e.token.as_str()), (16, "Freezable"));
            assert_eq!(
                e.message,
                "`Freezable` is a trait that isn't `pub`, and a `with` names only a `pub` trait"
            );
        } else {
            o.clean();
        }
    }
}

/// A default nothing offers calls the trait's other functions, which every offerer
/// has; one that reads what an offerer keeps is P0435 alone.
#[test]
fn a_default_nothing_offers_calls_the_traits_own_functions() {
    let Some(o) = build(&[(
        "scripts/slow.pta",
        "trait Freezable {
    fn is_frozen() -> bool
    fn is_thawed() -> bool => !is_frozen()
}
",
    )]) else {
        return;
    };
    o.clean();
    let Some(o) = build(&[(
        "scripts/slow.pta",
        "trait Freezable {
    fn is_frozen() -> bool
    fn is_thawed() -> bool => !frozen
}
",
    )]) else {
        return;
    };
    assert_eq!(said(&o), [("P0435", 3, "frozen".to_string())]);
}
