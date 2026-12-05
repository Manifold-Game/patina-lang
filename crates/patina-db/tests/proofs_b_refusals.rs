//! Proofs of decided rules the checker refuses with words (decision-proofs, unit
//! r4/proofs-b): lists and closures, maps' keys and unique values, ranges, requests,
//! `on start`, `extend`'s move rules, a client handler that draws, an event sent to
//! one player, and `pub` or `internal` at the top of a file. Each mod is built from
//! strings through every stage against Manifold's real host bundle; fails without an
//! engine.

mod review_sema_support;

use review_sema_support::*;

/// The errors of `src` built alone: (code, line, message).
fn errors(src: &str) -> Vec<(&'static str, u32, String)> {
    let o = alone(src).expect("an engine");
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.message))
        .collect()
}

fn has(got: &[(&'static str, u32, String)], code: &str, line: u32, words: &str) -> bool {
    got.iter()
        .any(|(c, l, m)| *c == code && *l == line && m.contains(words))
}

fn list_body(body: &str) -> String {
    format!(
        "component L {{
    var n = 0

    pub fn go() {{
        var xs = [1, 2]
        {body}
    }}
}}
"
    )
}

/// A closure computes a value and nothing else: it can't assign to a variable
/// outside it (an assignment is no value). There is no `each`, `clear`, `reversed`
/// or built-in `sum`: a list says it has none.
#[test]
fn a_list_has_no_each_clear_reversed_or_sum_and_a_closure_assigns_nothing() {
    let Some(_) = backend() else { return };
    let got = errors(&list_body("let ys = xs.filter(x => n = x)"));
    assert!(!got.is_empty(), "a closure assigning is refused: {got:?}");
    for (call, word) in [
        ("xs.each(x => x + 1)", "each"),
        ("xs.clear()", "clear"),
        ("let ys = xs.reversed()", "reversed"),
        ("n = xs.sum()", "sum"),
    ] {
        let got = errors(&list_body(call));
        assert!(
            has(&got, "P0206", 6, &format!("a list has no `{word}`")),
            "`{call}`: {got:?}"
        );
    }
    let got = errors(&list_body("n = sum(xs)"));
    assert!(has(&got, "P0208", 6, "no function `sum`"), "{got:?}");
}

/// A closure can't be returned (or passed, or kept in a `var`): it goes where a list
/// function takes one, or in a `let`.
#[test]
fn a_closure_is_refused_as_a_return_value() {
    let Some(_) = backend() else { return };
    let got = errors(
        "component L {
    var n = 0

    fn f() -> int {
        return x => x
    }

    fn g() {
        let c = x => x + 1
        return c
    }
}
",
    );
    assert!(
        has(
            &got,
            "P0914",
            5,
            "a closure goes where a list function takes one"
        ),
        "{got:?}"
    );
    assert!(has(&got, "P0914", 10, "`c` is a closure"), "{got:?}");
}

/// A `..T` parameter is refused on a request, an enum case and a host item, as on a
/// handler, an event and a trait's function.
#[test]
fn any_number_of_values_is_refused_on_a_request_an_enum_case_and_a_host_item() {
    let Some(_) = backend() else { return };
    let words = "only a function of the mod's components and structs takes any number of values";
    let got = errors(
        "component L {
    var n = 0

    on request go(player: Player, xs: ..int) {
        n = 1
    }
}
",
    );
    assert!(has(&got, "P0319", 4, words), "a request: {got:?}");
    let got = errors("enum Step {\n    keep(xs: ..int)\n    stop\n}\n");
    assert!(has(&got, "P0319", 2, words), "an enum case: {got:?}");
    let got = errors("host fn Player.shout(words: ..string)\n");
    assert!(has(&got, "P0319", 1, words), "a host item: {got:?}");
}

/// A map's keys are not structs, bools, floats or `text` (P0920); a map of unique
/// values isn't written out: it is filled in its var (P0920).
#[test]
fn struct_bool_float_and_text_keys_and_a_unique_map_written_out_are_refused() {
    let Some(_) = backend() else { return };
    let got = errors(
        "struct Pos { x: int, y: int }

component L {
    var a: [Pos: int] = [:]
    var b: [bool: int] = [:]
    var c: [float: int] = [:]
    var d: [text: int] = [:]
    var e: [string: int] = [:]
}
",
    );
    for (line, what) in [(4, "Pos"), (5, "bool"), (6, "float"), (7, "text")] {
        assert!(
            has(&got, "P0920", line, "a map's keys are ints, strings")
                && has(&got, "P0920", line, &format!("this is a {what}")),
            "{what}: {got:?}"
        );
    }
    assert_eq!(got.len(), 4, "a string key is a key: {got:?}");
    let got = errors(
        "pub amount Coins

component L {
    var m: [int: Coins] = [:]

    pub fn go() {
        let k = [1: Coins.mint(1, reason: \"x\")]
    }
}
",
    );
    assert!(
        has(
            &got,
            "P0920",
            7,
            "a map that holds items or coins is filled in its var"
        ),
        "{got:?}"
    );
}

/// A unique struct holding coins isn't destroyed (P0727): its coins would vanish.
/// A struct of an amount and a stack is kept in flight and in a map's entry, not in
/// a plain `var` or a list (P0407).
#[test]
fn a_unique_struct_of_coins_isnt_destroyed_or_kept_in_a_var_or_a_list() {
    let Some(_) = backend() else { return };
    let got = errors(
        "pub amount Coins
unique struct Bag { c: Coins }

component L {
    var m: [int: Bag] = [:]

    pub fn go() {
        let b = Bag(c: Coins.mint(1, reason: \"x\"))
        b.destroy()
    }
}
",
    );
    assert!(has(&got, "P0727", 9, "it can't be destroyed"), "{got:?}");
    let got = errors(
        "pub amount Coins
struct Sale { price: Coins, item: ItemStack }

component L {
    var one: Sale? = none
    var many: [Sale] = []
    var kept: [int: Sale] = [:]
}
",
    );
    assert!(has(&got, "P0407", 5, "can't be a Sale?"), "{got:?}");
    assert!(has(&got, "P0407", 6, "can't be a [Sale]"), "{got:?}");
    assert_eq!(got.len(), 2, "in a map's entry it is kept: {got:?}");
}

/// `extend` functions keep the move rules, since they may change things: a unique
/// value they take out of `self` and never hand on would vanish (P0706).
#[test]
fn extend_functions_keep_the_move_rules() {
    let Some(_) = backend() else { return };
    let got = errors(
        "pub amount Coins
unique struct Bag { c: Coins }

extend Bag {
    fn give() -> int {
        let x = self
        return 1
    }
}

component L { var n = 0 }
",
    );
    assert!(has(&got, "P0706", 7, "would vanish here"), "{got:?}");
}

/// A range lives in locals: no var's starting value, field default or parameter is
/// one (no range type is written).
#[test]
fn a_range_is_no_var_field_or_parameter() {
    let Some(_) = backend() else { return };
    let got = errors(
        "struct Span {
    r: int = 1..3
}

component L {
    var r = 1..3

    fn take(x: int) -> int => x

    pub fn go() {
        let n = take(1..3)
    }
}
",
    );
    assert!(
        has(&got, "P0409", 6, "a starting value must be"),
        "a var: {got:?}"
    );
    assert!(
        has(&got, "P0301", 11, "this is a range of ints"),
        "a parameter: {got:?}"
    );
    assert!(got.iter().any(|(_, l, _)| *l == 2), "a field: {got:?}");
}

/// None of a request's `Vec3`, `BlockPos` and `Entity` is optional or has a default.
#[test]
fn an_optional_or_defaulted_place_or_entity_in_a_request_is_refused() {
    let Some(_) = backend() else { return };
    for param in [
        "at: Vec3?",
        "at: BlockPos?",
        "at: Entity?",
        "at: Vec3 = Vec3(0, 0, 0)",
    ] {
        let got = errors(&format!(
            "component L {{
    var n = 0

    on request aim(player: Player, {param}) {{
        n = 1
    }}
}}
"
        ));
        assert!(
            got.iter().any(|(_, l, _)| *l == 4),
            "`{param}` is refused: {got:?}"
        );
    }
}

/// `on start` is given nothing (P0506); client code has no `on start` (P0853).
#[test]
fn on_start_takes_nothing_and_client_code_has_none() {
    let Some(_) = backend() else { return };
    let got = errors("component L {\n    var n = 0\n    on start(x: int) { n = 1 }\n}\n");
    assert!(
        has(&got, "P0506", 3, "`on start` is given nothing"),
        "{got:?}"
    );
    let got = errors("client component Look {\n    var n = 0\n    on start { n = 1 }\n}\n");
    assert!(has(&got, "P0853", 3, "not `on start`"), "{got:?}");
}

/// A client handler of a `sync` event can't draw: it runs once, and what it drew
/// would last no frame (P0860). There is no per-emit audience: `emit … to:` is no
/// statement.
#[test]
fn a_sync_events_client_handler_cant_draw_and_an_emit_has_no_audience() {
    let Some(_) = backend() else { return };
    let got = errors(
        "component Hero {
    sync event struck(n: int)
    on use(other) { emit struck(1) }
}

client component HeroLook {
    needs hero: Hero

    on hero.struck(n: int) {
        draw.line(from: entity.position, to: entity.position)
    }
}
",
    );
    assert!(
        has(
            &got,
            "P0860",
            10,
            "draws in `on frame`: an event's handler runs once"
        ),
        "{got:?}"
    );
    let got = errors(
        "component Hero {
    sync event struck(n: int)
    on use(by: Player) {
        emit struck(1) to: by
    }
}
",
    );
    assert!(has(&got, "P0101", 4, "`to`"), "{got:?}");
}

/// `pub` or `internal` on a constant at the top of a file is P0419, as on a
/// function: neither is offered to other mods yet.
#[test]
fn pub_or_internal_on_a_top_level_constant_is_refused() {
    let Some(_) = backend() else { return };
    for src in ["pub let size = 2\n", "internal let size = 2\n"] {
        let got = errors(src);
        assert_eq!(got.len(), 1, "{src}: {got:?}");
        assert!(
            has(&got, "P0419", 1, "isn't offered to others yet"),
            "{src}: {got:?}"
        );
    }
}

/// A value given on only one branch "might be gone" at the way out: with nothing
/// after the branch naming it, it might vanish there.
#[test]
fn a_value_given_on_one_branch_might_be_gone_at_the_way_out() {
    let Some(_) = backend() else { return };
    let got = errors(
        "component L {
    var stash: [int: ItemStack] = [:]

    pub fn maybe(item: ItemStack, first: bool) {
        if first { stash[1] = item }
    }
}
",
    );
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0706", "{got:?}");
    assert!(
        got[0].2.contains("`item` might vanish here")
            && got[0]
                .2
                .contains("given away on one branch above but not on the other"),
        "{got:?}"
    );
    assert_eq!(got[0].1, 5, "at the way out, after the branch: {got:?}");
}
