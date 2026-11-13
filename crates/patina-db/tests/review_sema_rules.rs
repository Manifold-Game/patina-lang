//! Review findings about what a declaration or a body may say: a trait's promises
//! (S8), names declared twice (S8, S11), `defer` (W12b), compute-only code (S10) and
//! the smaller holes of S12. Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::probe;

fn seen(o: &review_sema_support::Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn s8_a_function_that_fails_does_not_offer_one_that_cannot() {
    // The engine calls a motion's `step`; one that fails gives one value more than
    // the entry expects.
    let Some(o) = probe(
        "struct Drift: Motion {
    speed: speed
    fn step(body: Body, input: StepInput) -> Step fails Oops {
        if input.step > 10 { fail .bad }
        return .keep(body.velocity)
    }
}
component K6 {
    var n = 0
    on use(user: Player) {
        entity.motion.start(Drift(speed: 2m/s))
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0426", 3, "step"));
    assert_eq!(
        e.message,
        "`step` must be exactly as `Motion` says: `fn step(body: Body, input: StepInput) -> Step`"
    );
}

#[test]
fn s8_a_trait_s_function_fails_as_the_trait_says() {
    let Some(o) = probe(
        "trait Risky {
    fn go(n: int) -> int fails Oops
}
struct Sure: Risky {
    x: int
    fn go(n: int) -> int fails Oops { return n }
}
struct Unsure: Risky {
    x: int
    fn go(n: int) -> int { return n }
}
component K6b { var n = 0 }
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0426", 10, "go"));
    assert_eq!(
        e.message,
        "`go` must be exactly as `Risky` says: `fn go(n: int) -> int fails Oops`"
    );
}

#[test]
fn s8_two_functions_of_one_name_are_an_error_at_the_second() {
    // Both bodies were emitted under one name, and the call took whichever the
    // module kept.
    let Some(o) = probe(
        "component Q4 {
    var n = 0
    fn bump() { n += 1 }
    fn bump() { n += 100 }
    fn bump(by: int) { n += by }
    on use(user: Player) { bump() }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0402", 4, "bump".to_string()),
            ("P0402", 5, "bump".to_string())
        ]
    );
    assert_eq!(o.errors()[0].message, "`bump` already belongs to `Q4`");
}

#[test]
fn s11_a_member_s_name_is_taken_whatever_kind_took_it() {
    // A var after a function of its name, and a parameter named like a function
    // declared later, were accepted.
    let Some(o) = probe(
        "component G4 {
    var n = 0
    fn foo() { n = 1 }
    var foo = 0
    fn a(later: int) { n = later }
    fn later() { n = 2 }
    on use(user: Player) { foo() }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0402", 4, "foo".to_string()),
            ("P0202", 5, "later".to_string())
        ]
    );
}
