//! Review finding S11 (and SY12's checker half): the rules for names. Types are
//! Capitalized and values lowercase wherever a name is declared (C8); a type's name is
//! its own; `extend` may be written more than once. Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::{Out, probe};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn s11_types_are_capitalized_and_values_lowercase_wherever_declared() {
    // Only a component's name, vars, settings and functions were checked.
    let Some(o) = probe(
        "struct lower {
    X: int
}
enum phase2 { Big, small }
enum Shape { Round(Radius: int), flat }
trait walker {
    fn Go(Far: int) -> int
}
pub amount gems
component G8 {
    needs Thing: Lib
    event Fired
    var n = 0
    fn f(X: int) {
        let Y = X
        n = Y
        emit Fired
    }
    on use(Who: Player) {
        for I in [1, 2] { n += I }
        let o: int? = 3
        if let Found = o { n = Found }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0401", 1, "lower".to_string()),
            ("P0405", 2, "X".to_string()),
            ("P0401", 4, "phase2".to_string()),
            ("P0405", 4, "Big".to_string()),
            ("P0405", 5, "Round".to_string()),
            ("P0405", 5, "Radius".to_string()),
            ("P0401", 6, "walker".to_string()),
            ("P0405", 7, "Go".to_string()),
            ("P0405", 7, "Far".to_string()),
            ("P0401", 9, "gems".to_string()),
            ("P0405", 11, "Thing".to_string()),
            ("P0405", 12, "Fired".to_string()),
            ("P0405", 14, "X".to_string()),
            ("P0405", 15, "Y".to_string()),
            ("P0405", 19, "Who".to_string()),
            ("P0405", 20, "I".to_string()),
            ("P0405", 22, "Found".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(e[0].message, "struct names are Capitalized: `lower`");
    assert_eq!(e[0].fix, "rename it `Lower`");
    assert_eq!(
        e[1].message,
        "values and fields start with a small letter: `X`"
    );
}
