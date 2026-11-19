//! Review finding S9 (and IR-F12's `/` items): numbers follow decisions B8 and C6 as
//! written (call G). Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::{Out, probe};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn s9_slash_divides_exactly() {
    // `7 / 2` was an error ("on ints use `div`"); decisions: it is 3.5.
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component N01 {
    var ratio = 0.0
    var left: time = 0
    fn half() -> float {
        return 7 / 2
    }
    fn share(total: int, among: int) -> float {
        return total / among
    }
    fn a() {
        let q: time = 8min / 2
        let per: speed = 10m / 2s
        let times: float = 30s / 10s
        ratio = half() + share(7, among: 2) + times
        left = q
    }
}
",
        )
    }) else {
        return;
    };
    let pir = o.clean().pir("N01.half");
    assert!(
        pir.contains("DivS.F64 7f64, 2f64"),
        "an exact division of 7.0 by 2.0:\n{pir}"
    );
    let pir = o.pir("N01.share");
    assert_eq!(
        pir.matches("I64ToF64").count(),
        2,
        "both ints become floats:\n{pir}"
    );
    assert!(pir.contains("DivS.F64"), "{pir}");
}

#[test]
fn s9_a_float_from_slash_does_not_become_an_int() {
    // Where the result must be an int, the mistake is the `/`: `div` is offered.
    let Some(o) = probe(
        "component N01b {
    var clicks = 0
    fn a(n: int) -> int {
        clicks = clicks / 10
        clicks /= 2
        let whole: int = n / 2
        return n / 3
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0304", 4, "/".to_string()),
            ("P0304", 5, "/=".to_string()),
            ("P0304", 6, "/".to_string()),
            ("P0304", 7, "/".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "`/` divides exactly, which gives a float; on ints use `div`"
    );
    assert_eq!(e[0].fix, "use `div`");
    assert_eq!(
        e[1].message,
        "`/=` divides exactly, which gives a float, and an int can't hold one"
    );
}

#[test]
fn s9_a_quantity_is_scaled_by_a_plain_number() {
    let Some(o) = probe(
        "component N05 {
    var t: time = 0
    var d: distance = 0
    var ratio = 0.0
    fn a(n: int) {
        t *= 2.0
        t *= 2
        t *= n
        t /= 2
        d -= 0
        d = d * n + 2 * d
        ratio /= 2.0
        ratio *= 3
        t = t * n / 4
    }
}
",
    ) else {
        return;
    };
    let pir = o.clean().pir("N05.a");
    assert!(pir.contains("DivS.F64"), "`/=` divides:\n{pir}");
}

#[test]
fn s9_a_quantity_is_not_scaled_by_a_quantity() {
    // `t *= 2s` was accepted: a time times a time, kept as a time.
    let Some(o) = probe(
        "component N04 {
    var t: time = 0
    var d: distance = 0
    var ratio = 0.0
    fn a() {
        t *= 2s
        d *= 3m
        t /= 2s
        ratio *= 2s
        let wrong = 2m / 8rad
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0311", 6, "2s".to_string()),
            ("P0311", 7, "3m".to_string()),
            ("P0311", 8, "2s".to_string()),
            ("P0311", 9, "2s".to_string()),
            ("P0311", 10, "8rad".to_string())
        ]
    );
    assert_eq!(
        o.errors()[0].message,
        "`*=` scales `t` by a plain number, but this is a time"
    );
}

#[test]
fn s9_a_plain_number_where_a_quantity_is_wanted_is_offered_its_own_unit() {
    // The fix always said `s`: `let d: distance = 5` was offered `5s`, a time.
    let Some(o) = probe(
        "component Q2 {
    var n = 0
    fn a() {
        let d: distance = 5
        let v: speed = 3
        let t: time = 2
        let turn: angle = 90
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e.iter().map(|e| (e.code, e.line, e.fix.as_str())).collect();
    assert_eq!(
        got,
        [
            ("P0324", 4, "Change to 5m"),
            ("P0324", 5, "Change to 3m/s"),
            ("P0324", 6, "Change to 2s"),
            ("P0324", 7, "Change to 90deg")
        ],
        "{e:#?}"
    );
    assert_eq!(e[0].help, "Only `0` works without a unit. Write `5m`.");
}

#[test]
fn s9_the_smallest_int_can_be_written() {
    let Some(o) = probe(
        "component T30 {
    var least = -9223372036854775808
    fn a() -> int {
        let low = -9223372036854775808
        return low + 1
    }
    fn b() -> int {
        return -9223372036854775809
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [("P0302", 8, "9223372036854775809".to_string())]);
}
