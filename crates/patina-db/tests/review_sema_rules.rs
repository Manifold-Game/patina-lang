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

#[test]
fn s11_no_local_takes_a_member_s_name() {
    // Only `let` and a component's parameters were checked (C7).
    let Some(o) = probe(
        "struct V3 {
    x: int
    fn twice(x: int) -> int {
        return x * 2
    }
    fn more() -> int {
        let x = 2
        return x
    }
}
component C15 {
    needs lib: Lib
    var clicks = 0
    on use(user: Player) {
        for clicks in [1, 2] { user.tell(\"{clicks}\") }
        let o: int? = 3
        if let clicks = o { user.tell(\"{clicks}\") }
        let n = match lib.risky(1) {
            clicks: int => clicks
            else => 0
        }
        clicks = n + V3(x: 1).twice(5)
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0202", 3, "x".to_string()),
            ("P0202", 7, "x".to_string()),
            ("P0202", 15, "clicks".to_string()),
            ("P0202", 17, "clicks".to_string()),
            ("P0202", 19, "clicks".to_string())
        ]
    );
    assert_eq!(o.errors()[2].message, "`clicks` already belongs to `C15`.");
}

#[test]
fn bk1_a_function_is_not_named_like_an_event_its_component_handles() {
    // The handler and the function were one name in the module: the function's body
    // replaced the handler's, without a word.
    let Some(o) = probe(
        "component X {
    sync var n = 0
    on use(other) {
        n += 1
    }
    fn use(who: Entity) { n += 100 }
    fn load() { n += 100 }
    on load { n += 1 }
    fn touch() { n = 0 }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0416", 6, "use".to_string()),
            ("P0416", 7, "load".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "`use` is the event `X` handles, so it can't also be a function's name"
    );
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0416")
        .unwrap();
    let text = o.db.file("scripts/p.pta").unwrap();
    let (at, label) = &d.labels[0];
    assert_eq!(&text[at.start as usize..at.end as usize], "use");
    assert_eq!(label, "handled here");
}

#[test]
fn w12c_two_handlers_of_one_event_that_both_wait_are_two_functions() {
    // Both got the name `Pad.touch#wait`: an internal error at link.
    let Some(o) = probe(
        "component Pad {
    sync var stage = 0
    on touch(player: Player) {
        wait 1s
        stage = 1
        player.tell(\"a player\")
    }
    on touch(thing: Entity) {
        wait 5s
        stage = 2
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert!(o.pir("Pad.touch(Player)#wait").contains("tell"));
    assert!(!o.pir("Pad.touch#wait").contains("tell"));
}

#[test]
fn w12b_a_defer_does_not_return_or_fail() {
    // A `return` in a defer replaced the function's result and skipped the defers
    // before it; at a cancelled wait it turned the cancel into a normal return.
    let Some(o) = probe(
        "component T13 {
    needs lib: Lib
    var clicks = 0
    fn risky(n: int) -> int fails Oops {
        defer { clicks = 1 }
        defer {
            if n > 5 { fail .bad }
            if n > 3 { return 99 }
            let v = try lib.risky(n)
            clicks = lib.risky(v) ?? return 0
        }
        return n
    }
    fn slow() {
        defer { return }
        wait 2s
        clicks = 4
    }
    fn fine() {
        defer {
            clicks = lib.risky(1) ?? 0
            if clicks > 3 { clicks = 0 }
        }
        clicks += 1
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0816", 7, "fail".to_string()),
            ("P0816", 8, "return".to_string()),
            ("P0816", 9, "try".to_string()),
            ("P0816", 10, "return".to_string()),
            ("P0816", 15, "return".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "a `defer` can't fail: it runs as its block ends, when the function's result is already decided"
    );
    assert_eq!(
        e[1].message,
        "a `defer` can't `return`: it runs as its block ends, when the function's result is already decided"
    );
}

#[test]
fn s10_a_struct_s_function_reaches_the_world_through_nothing() {
    // The host's own members were refused; a function added to `Entity`, a
    // component on an entity and an amount were not. Now each is a change.
    let Some(o) = probe(
        "pub amount Gems
extend Entity {
    pub fn boom() { despawn() }
}
struct Inner {
    n: int
    fn twice() -> int { return n * 2 }
}
struct S {
    who: Entity
    inner: Inner
    fn f() -> int {
        who.boom()
        who.Lib.bump()
        let g = Gems.mint(1, reason: \"from a struct\")
        g.burn(reason: \"gone\")
        return inner.twice() + own()
    }
    fn own() -> int { return 1 }
}
component B10 {
    var n = 0
    on use(user: Player) { n = S(who: entity, inner: Inner(n: 1)).f() }
}
",
    ) else {
        return;
    };
    // Since rung 13 (question 1) a struct's function may read anything and change
    // nothing, by H3's one rule: its first change is said, through what it calls.
    assert_eq!(seen(&o), [("P0491", 13, "boom".to_string())]);
    let e = &o.errors()[0];
    assert_eq!(
        e.message,
        "`f` only works things out: a struct's function changes nothing."
    );
    assert!(e.help.starts_with("`boom` calls `despawn`"), "{}", e.help);
}

#[test]
fn s10_an_upgrade_does_nothing_but_compute_wherever_it_is_written() {
    // `calc() ?? 0` hid the call from the upgrade's rules.
    let Some(o) = probe(
        "struct Pair {
    a: int
    b: int
}
component C17 {
    var total = 0
    fn calc() -> int fails Oops { return 5 }
    fn plain() -> int { return 1 }
    upgrade(old) {
        total = calc() ?? 0
        total = Pair(a: plain(), b: 2).a
        total = calc() ?? return
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0966", 10, "calc()".to_string()),
            ("P0966", 11, "plain()".to_string()),
            ("P0966", 12, "calc()".to_string())
        ]
    );
}

#[test]
fn s12_a_function_gives_its_value_on_every_path_not_only_its_last_line() {
    // "Must give back an int" asked for a `return` as the last statement (O2).
    let Some(o) = probe(
        "component C16 {
    var n = 0
    var phase = Phase.waiting
    fn sign(x: int) -> int {
        if x > 0 { return 1 } else if x < 0 { return -1 } else { return 0 }
    }
    fn stage() -> int {
        match phase {
            .waiting => return 1
            else => return 2
        }
    }
    fn found(m: int?) -> int {
        if let v = m { return v } else { return 0 }
    }
    fn half(x: int) -> int {
        if x > 0 { return 1 }
    }
    on use(user: Player) { n = sign(3) + stage() + found(none) + half(1) }
}
",
    ) else {
        return;
    };
    // Only `half` can fall off its end; the error is at its closing brace.
    assert_eq!(seen(&o), [("P0319", 18, String::new())]);
}

#[test]
fn s12_a_bare_last_value_is_one_error_with_its_fix() {
    // It was "this value is never used" and "must give back an int": two errors
    // and no fix (O2 asks for one error with a quick fix).
    let Some(o) = probe(
        "component Bare {
    var n = 0
    fn one() -> int {
        n + 1
    }
    on use(user: Player) { n = one() }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0319", 4, "n + 1"));
    assert_eq!(e.fix, "Add return");
    assert!(o.fixed().contains("        return n + 1\n"));
}

#[test]
fn s12_a_match_used_as_a_statement_does_not_compare_its_arms() {
    let Some(o) = probe(
        "component C18 {
    var phase = Phase.waiting
    var n = 0
    fn count_up() -> int {
        n += 1
        return n
    }
    fn reset() { n = 0 }
    on use(user: Player) {
        match phase {
            .waiting => count_up()
            .playing => reset()
            .done => reset()
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn s12_an_arm_that_leaves_gives_no_value_and_needs_none() {
    let Some(o) = probe(
        "component M21 {
    var phase = Phase.waiting
    var n = 0
    fn a() {
        let v = match phase {
            .waiting => 1
            .playing => 2
            else => return
        }
        n = v
    }
    on use(user: Player) { a() }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn s12_one_mistake_is_one_error() {
    // A wrong reason for `fail` was also "must give back an int"; `let x = none`
    // built.
    let Some(o) = probe(
        "component E20 {
    var n = 0
    fn a() -> int fails Oops {
        fail Phase.done
    }
    on use(user: Player) {
        let x = none
        n = a() ?? 0
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0705", 4, "Phase.done".to_string()),
            ("P0412", 7, "none".to_string())
        ]
    );
}

#[test]
fn s12_an_arm_that_can_never_run_is_an_error() {
    let Some(o) = probe(
        "component G5 {
    needs lib: Lib
    var phase = Phase.waiting
    var n = 0
    on use(user: Player) {
        match phase {
            .waiting => { n = 1 }
            .waiting => { n = 2 }
            else => { n = 3 }
            .done => { n = 4 }
        }
        n = match lib.risky(1) {
            v: int => v
            w: int => w
            else => 0
            else => 1
        }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0713", 8, "waiting".to_string()),
            ("P0713", 10, "done".to_string()),
            ("P0713", 14, "w".to_string()),
            ("P0713", 16, "else".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "this arm can never run: `.waiting` is matched by an arm above"
    );
    assert_eq!(
        e[1].message,
        "this arm can never run: the `else` above takes everything left"
    );
}

#[test]
fn s12_a_member_whose_declaration_failed_is_one_error() {
    // Each use of `x` was "there is no `x` here" after the one real mistake, and
    // `var a: int? = none` was two errors. (An `int?` var is allowed since
    // lang-core-1; a list that may be missing is still refused.)
    let Some(o) = probe(
        "component D1 {
    var x: Nope = 0
    var a: [int]? = none
    let s: Nope = 3
    let t = entity
    var n = 0
    on use(user: Player) {
        x = x + 1
        n = a ?? 0
        n = t + s
        if x > 2 { n = 1 }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0201", 2, "Nope".to_string()),
            ("P0407", 3, "[int]?".to_string()),
            ("P0201", 4, "Nope".to_string()),
            ("P0409", 5, "entity".to_string())
        ]
    );
}

#[test]
fn s12_what_is_not_built_says_so_where_it_is_written() {
    // `let x: int? = 5` was taken as an int; `b: int = 2` dropped its default and
    // the call was told it "needs its `b`". Since rung 13 a setting that may be
    // `none` is built for a value written out; one of a placed thing is not.
    let Some(o) = probe(
        "component D2 {
    let x: int? = 5
    let spot: Marker?
    var n = 0
    fn add(a: int, b: int = 2) -> int { return a + b }
    on use(user: Player) { n = add(1, b: 2) + (x ?? 0) }
}
",
    ) else {
        return;
    };
    // A parameter's default is built since base-lib-3: only the setting is said.
    assert_eq!(seen(&o), [("P0414", 3, "Marker?".to_string())]);
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "a setting that may be `none` holds a value written out in this compiler"
    );
}

#[test]
fn s12_a_need_or_an_event_that_does_not_exist_is_an_error_where_it_is_declared() {
    // Both built: the need was reported only when used, the event never.
    let Some(o) = probe(
        "component G2 {
    needs nothing: Nope
    needs lib: Lib
    var n = 0
    on lib.nope { n = 1 }
    on use(user: Player) { n = 2 }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0210", 2, "Nope".to_string()),
            ("P0501", 5, "lib.nope".to_string())
        ]
    );
    assert_eq!(o.errors()[1].message, "`Lib` has no event `nope`");
}

#[test]
fn s12_an_unknown_need_that_is_used_is_still_one_error() {
    let Some(o) = probe(
        "component G2b {
    needs nothing: Nope
    var n = 0
    on use(user: Player) {
        nothing.bump()
        n = nothing.reach(1)
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [("P0210", 2, "Nope".to_string())]);
}

#[test]
fn s12_if_let_over_a_call_that_can_fail_takes_its_success() {
    // It was "the failure must be handled" and "this is always an int": two
    // errors, neither saying that decisions A1 allows it. Since rung 12 it is
    // built: the success is bound, and `else` is the failure.
    let Some(o) = probe(
        "component C1 {
    needs lib: Lib
    var n = 0
    on use(user: Player) {
        if let v = lib.risky(1) { n = v }
    }
}
",
    ) else {
        return;
    };
    o.clean();
    // The success's type, when written, is the call's.
    let Some(o) = probe(
        "component C1 {
    needs lib: Lib
    var n = 0
    on use(user: Player) {
        if let v: bool = lib.risky(1) { n = 1 } else { n = 2 }
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.token.as_str()), ("P0711", "bool"));
    assert_eq!(e.message, "the success is an int, so this can't be a bool");
}

#[test]
fn s12_a_struct_value_that_names_no_field_is_one_error() {
    // It was "each value says which field it is" and "this `V4` needs its `x`".
    let Some(o) = probe(
        "struct V4 {
    x: int
    y: int
}
component E42 {
    var n = 0
    on use(user: Player) {
        let v = V4(1)
        n = v.x
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [("P0430", 8, "1".to_string())]);
}

#[test]
fn s12_labels_out_of_order_are_one_error_that_says_so() {
    // It was two errors saying "`add` has no `c:`" and "has no `b:`": it has both.
    let Some(o) = probe(
        "component E30 {
    var n = 0
    var on_it = false
    fn add(a: int, b: int, c: bool) -> int {
        if c { return a + b }
        return a
    }
    on use(user: Player) {
        n = add(1, c: on_it, b: 2)
        n = add(1, d: 2, c: true)
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0316", 9, "b".to_string()),
            ("P0316", 10, "d".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "`b:` goes before `c:`: arguments are written in the order `add` declares them"
    );
    assert_eq!(e[1].message, "`add` has no `d:`; this argument is `b:`");
}

/// D61: a labelled argument bound by its place, so a parameter with a default
/// could not be left out before a later one: `P(a: 1, c: 5)` said "`P` has no
/// `c:`; this argument is `b:`".
#[test]
fn d61_a_labelled_argument_skips_the_defaults_before_it() {
    let Some(o) = probe(
        "struct P {
    a: int
    b: int = 2
    c: int = 3
}
component E31 {
    var n = 0
    fn add(a: int, b: int) -> int {
        return a + b
    }
    on use(user: Player) {
        let p = P(a: 1, c: 5)
        n = p.b + p.c
        n = add(1, e: 2)
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [("P0316", 14, "e".to_string())],
        "{:#?}",
        o.errors()
    );
    // A label no parameter has, in a place no other argument takes: that
    // parameter's, misspelt.
    let e = o.errors();
    assert_eq!(e[0].message, "`add` has no `e:`; this argument is `b:`");
}

/// D61: a parameter's default, once refused (P0911), left the parameter required, so a
/// call that left it out was told it needs it too. Since base-lib-3 the default is
/// built: a call that leaves the parameter out passes it, and nothing is said.
#[test]
fn d61_a_default_fills_the_call_that_leaves_it_out() {
    let Some(o) = probe(
        "component D3 {
    var n = 0
    fn add(a: int, b: int = 2) -> int { return a + b }
    on use(user: Player) { n = add(1) }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [], "{:#?}", o.errors());
}

/// A parameter's default not written out is P0409, as a var's start and a setting's
/// default are. base-lib-3 shared a request's check, so it said P0512, a request's
/// code (batch K).
#[test]
fn d61_a_default_not_written_out_is_p0409() {
    let Some(o) = probe(
        "component D4 {
    var n = 0
    fn add(a: int, b: int = n, c: bool = 3) -> int { return a + b }
    on use(user: Player) { n = add(1, b: 2, c: true) }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [("P0409", 3, "n".to_string()), ("P0409", 3, "3".to_string())],
        "{:#?}",
        o.errors()
    );
    let e = o.errors();
    assert_eq!(e[1].message, "a parameter's default is a bool written out");
}

#[test]
fn s12_reading_a_needed_component_s_var_says_it_is_not_built() {
    // It said "another component's state is changed only through its functions"
    // of a read, which changes nothing (C3 lets vars be read).
    let Some(o) = probe(
        "component C26 {
    needs lib: Lib
    var n = 0
    on use(user: Player) { n = lib.total }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0909", 4, "total"));
    assert_eq!(
        e.message,
        "reading another component's var isn't built in this compiler yet"
    );
}

#[test]
fn s12_a_copy_of_a_parameter_keeps_what_its_with_says() {
    // `let e = other` then `e.Lib.bump()` built, though `other.Lib.bump()` is the
    // designed "might not have a Lib".
    let direct = "component B11 {
    on touch(other: Entity) {
        other.Lib.bump()
    }
}
";
    let copied = "component B11 {
    on touch(other: Entity) {
        let e = other
        let f = e
        f.Lib.bump()
    }
}
";
    let (Some(d), Some(c)) = (probe(direct), probe(copied)) else {
        return;
    };
    let (d, c) = (d.only(), c.only());
    assert_eq!((d.code, d.line, d.token.as_str()), ("P0212", 2, "other"));
    assert_eq!(c, d);
    // With it said, the copy is as good as the parameter.
    let Some(o) = probe(
        "component B11 {
    on touch(other: Entity with Lib) {
        let e = other
        e.Lib.bump()
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

/// D51: a parameter's `with` was not asked of what its callers passed, so the
/// function's `p.Lib` met an entity without one.
#[test]
fn d51_a_parameters_with_is_asked_of_what_is_passed() {
    let Some(o) = probe(
        "component Teller {
    fn pay(p: Entity with Lib) {
        p.Lib.bump()
    }
    fn pick(e: Entity) -> Entity {
        return e
    }
    on touch(other: Entity) {
        pay(other)
    }
    on use(by: Entity with Lib) {
        pay(pick(by))
        pay(by)
    }
}
",
    ) else {
        return;
    };
    // What a function gives says nothing of what it carries (a return type has no
    // `with` yet): passing it on is not refused here, and the engine refuses the
    // call at run time if it has none.
    assert_eq!(
        seen(&o),
        [("P0212", 8, "other".into())],
        "{:#?}",
        o.errors()
    );
}

/// D51: `x.Lib.f()` on what a function gives or a struct's field: nothing says what
/// those carry (a return type and a field have no `with` yet), so it is left to the
/// engine, which refuses the call at run time, as for `player.realm.X`. A copy of
/// a value whose `with` is known is checked as that value.
#[test]
fn d51_a_receiver_is_refused_only_when_what_it_carries_is_known() {
    let Some(o) = probe(
        "struct Pair {
    who: Entity
}
component B12 {
    fn pick(e: Entity) -> Entity {
        return e
    }
    on touch(other: Entity with Lib) {
        let h = Pair(who: other)
        h.who.Lib.bump()
        pick(other).Lib.bump()
    }
    on use(by: Player) {
        let me = by
        me.Lib.bump()
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [("P0212", 13, "by".into())], "{:#?}", o.errors());
}

/// D51: a `with` naming a struct (whose functions' holder carries its name) or no
/// component at all was taken: the narrowing was always true, and a handler whose
/// parameter said `with Nope` ran for everyone.
#[test]
fn d51_with_names_a_component() {
    let Some(o) = probe(
        "struct Drift {
    speed: speed
}
component B13 {
    on use(by: Player with Nope) {
        return
    }
    on touch(other: Entity) {
        if let t: Entity with Drift = other {
            return
        }
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str(), e.message.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("P0210", 5, "Nope", "there is no component `Nope`"),
            ("P0210", 9, "Drift", "`Drift` is a struct, not a component"),
        ],
        "{e:#?}"
    );
}
