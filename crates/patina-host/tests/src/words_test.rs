use super::*;

fn profile(text: &str) -> SurfaceProfile {
    SurfaceProfile::parse(text).expect("a profile")
}

#[test]
fn a_profile_may_declare_no_core_word() {
    let bad = [
        (
            r#"{ "kinds": { "while": { "class": "attached", "shape": "body" } } }"#,
            "the kind `while` is on the core's keywords",
        ),
        (
            r#"{ "modifiers": { "every": { "class": "affine", "on": ["struct"] } } }"#,
            "the modifier `every` is on the core's words by position",
        ),
        (
            r#"{ "sides": { "s": { "role": "authority" } }, "contexts": { "const": { "side": "s" } } }"#,
            "the context `const` is on the core's future words",
        ),
        (
            r#"{ "reserved": ["yield"] }"#,
            "the reserved word `yield` is on the core's future words",
        ),
    ];
    for (text, why) in bad {
        let err = SurfaceProfile::parse(text).unwrap_err();
        assert!(err.contains(why), "{text}: {err}");
    }
    // A side's key is the profile's own name, never written in a script.
    profile(r#"{ "sides": { "host": { "role": "authority" } } }"#);
    // A word the language decided against is the host's to take.
    profile(r#"{ "kinds": { "loop": { "class": "attached", "shape": "body" } } }"#);
}

#[test]
fn identical_declarations_merge() {
    let a = profile(
        r#"{ "kinds": { "actor": { "class": "attached", "shape": "body" } }, "reserved": ["actor"] }"#,
    );
    let b = profile(
        r#"{ "kinds": { "actor": { "class": "attached", "shape": "body" },
                        "points": { "class": "conserved", "shape": "bare" } },
             "reserved": ["actor", "points"] }"#,
    );
    let m = merge([("physics", &a), ("economy", &b)]).expect("they agree");
    assert_eq!(m.kinds.keys().collect::<Vec<_>>(), ["actor", "points"]);
    assert_eq!(m.reserved, ["actor", "points"]);
}

#[test]
fn different_declarations_name_both_sources() {
    let a = profile(r#"{ "kinds": { "actor": { "class": "attached", "shape": "body" } } }"#);
    let b = profile(r#"{ "kinds": { "actor": { "class": "tool", "shape": "body" } } }"#);
    let err = merge([("physics", &a), ("editor", &b)]).unwrap_err();
    assert_eq!(
        err,
        "surface: `actor` is declared as a kind by `physics` and differently by `editor`"
    );
    // A word one source makes a kind and another a modifier is refused as one
    // profile's would be.
    let c = profile(r#"{ "modifiers": { "actor": { "class": "affine", "on": ["struct"] } } }"#);
    let err = merge([("physics", &a), ("data", &c)]).unwrap_err();
    assert!(err.contains("both a kind and a modifier"), "{err}");
}
