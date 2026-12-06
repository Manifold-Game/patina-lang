//! Review findings about starting values and defaults, end to end: negative starts
//! and a struct's field defaults (S4 = IR-F10d). Each case is a reviewer's probe.

mod review_sema_support;
use patina_backend::HostBackend as _;
use review_sema_support::{assets, backend, probe, read};

/// Each setting of the first component of `src` with its tooltip, read against the
/// real host prelude.
fn tooltips(src: &str) -> Option<Vec<(String, Option<String>)>> {
    let backend = backend()?;
    let prelude = backend.prelude();
    let parse = patina_syntax::parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let assets = assets();
    let items = patina_sema::file_items(
        "scripts/t.pta",
        &parse.tree,
        &patina_sema::ItemCx {
            prelude: &prelude,
            assets: &assets,
            src,
            amounts: &[],
            file: "",
            dialect: backend.dialect(),
        },
    );
    Some(
        items.components[0]
            .settings
            .iter()
            .map(|s| (s.name.clone(), s.tooltip.clone()))
            .collect(),
    )
}

#[test]
fn s4_a_var_that_starts_negative_exists_and_is_used() {
    // `var temp = -0.5` was dropped without a word, so each use was "nothing called
    // `temp`".
    let Some(o) = probe(
        "component N08 {
    var temp = -0.5
    var cold: time = -5s
    fn a() {
        temp += 1.0
        cold += 1s
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn s4_field_defaults_of_the_wrong_type_are_errors_at_the_struct() {
    let Some(o) = probe(
        "struct P {
    x: int = \"hello\"
    t: time = 5
    b: bool = 3
}
component B4 {
    var n = 0
    on use(user: Player) {
        let p = P()
        n = p.x + 1
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("P0301", 2, "\"hello\""),
            ("P0301", 3, "5"),
            ("P0301", 4, "3")
        ],
        "{e:#?}"
    );
}

#[test]
fn s4_a_negative_field_default_is_the_default() {
    let Some(o) = probe(
        "struct Neg {
    x: int = -1
}
component M07 {
    var n = 0
    on use(user: Player) {
        n = Neg().x
    }
}
",
    ) else {
        return;
    };
    let pir = o.clean().pir("M07.use");
    assert!(pir.contains("-1i64"), "{pir}");
}

#[test]
fn s4_a_default_for_a_field_that_may_be_missing_is_there() {
    // `m: int? = 5` and `a: bool? = true` were put in the slot that says whether the
    // value is there: an internal error, or a wrong value read from the next field.
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "struct Maybe {
    m: int? = 5
    b: int = 7
}
struct Flags {
    a: bool? = true
    b: bool = true
}
component T23 {
    var n = 0
    fn later() -> int {
        let s = Maybe()
        return s.b + (s.m ?? 0)
    }
    fn flag() -> bool {
        let f = Flags()
        return f.b
    }
    on use(user: Player) {
        n = later()
        if flag() { n = Maybe().b }
    }
}
",
        )
    }) else {
        return;
    };
    let pir = o.clean().pir("T23.later");
    // `Maybe()` is three values: there, 5, 7.
    assert!(
        pir.contains("1i32") && pir.contains("5i64") && pir.contains("7i64"),
        "{pir}"
    );
    let pir = o.pir("T23.flag");
    // `Flags()` is three values: there, true, true.
    assert_eq!(pir.matches("= 1i32").count(), 3, "{pir}");
}

#[test]
fn bk4_a_setting_s_tooltip_is_the_comment_at_the_end_of_its_own_line() {
    // It was read from the line after: every tooltip was missing or another
    // member's.
    let Some(t) = tooltips(
        "component T {
    let greeting = \"hi\"   // shown to \"new\" players
    let url = \"http://example.com/a\"
    let limit = -5      // the lowest it goes
    let hill: Zone               // click the hill in the viewport to set it
    needs score: Other      // not a setting's
    let pivot = entity.model.part(\"hinge\")   // a dropdown of the model's parts
    let a = 1; let b = 2 // the second's
    let quiet = 3

    // A comment on a line of its own is nobody's tooltip.
    let last = 4m // the last one
}
component Other { var n = 0 }
",
    ) else {
        return;
    };
    let got: Vec<(&str, Option<&str>)> = t
        .iter()
        .map(|(n, tip)| (n.as_str(), tip.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            ("greeting", Some("shown to \"new\" players")),
            ("url", None),
            ("limit", Some("the lowest it goes")),
            ("hill", Some("click the hill in the viewport to set it")),
            ("pivot", Some("a dropdown of the model's parts")),
            ("a", None),
            ("b", Some("the second's")),
            ("quiet", None),
            ("last", Some("the last one")),
        ]
    );
}

#[test]
fn bk4_the_repo_s_own_scripts_get_their_tooltips() {
    let Some(hinge) = tooltips(&read("tests/mods/patina-door/scripts/hinge.pta")) else {
        return;
    };
    assert_eq!(
        hinge[0],
        (
            "pivot".to_string(),
            Some("a dropdown of the model's parts".to_string())
        )
    );
    // The component is the file's first; its enum is declared by the build, not
    // needed for the settings.
    let koth = tooltips(&read("tests/mods/patina-koth/scripts/king_of_the_hill.pta")).unwrap();
    assert_eq!(
        koth[0],
        (
            "hill".to_string(),
            Some("click the hill in the viewport to set it".to_string())
        )
    );
    assert_eq!(koth[1], ("min_players".to_string(), None));
    let cooldown = tooltips(&read("crates/patina-db/tests/fixtures/cooldown.pta")).unwrap();
    assert_eq!(
        cooldown[0],
        (
            "length".to_string(),
            Some("how long it takes to recharge".to_string())
        )
    );
}
