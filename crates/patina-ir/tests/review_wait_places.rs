//! Where a wait may not stand (review finding W8): a wait, or a call that waits,
//! in the middle of an expression is refused where it stands (P0811).

mod support;

use crate::support::{check, compile};
use patina_interp::front::render;

/// The first error of a script, as `line:col code`.
fn first_error(src: &str) -> String {
    let c = check(src);
    assert!(c.compiled.is_none(), "it built");
    let all = render(src, &c.diagnostics);
    let first = all.lines().next().unwrap_or_default();
    first.split(' ').take(2).collect::<Vec<_>>().join(" ")
}

fn waits_in(body: &str) -> String {
    format!(
        "struct Pair {{
    a: int
    b: int
}}
enum Mode {{ a, b }}
enum Oops {{ low }}

component T {{
    sync var stage = 0
    sync var presses = 0
    sync var mode = Mode.a
    var running: Task? = none

    fn slow() -> int {{
        wait 1s
        return 3
    }}

    fn make() -> Pair {{
        wait 1s
        return Pair(a: 1, b: 2)
    }}

    fn risky() -> int fails Oops {{
        return 1
    }}

    fn with_arg(n: int) {{
        wait 1s
    }}

    fn go() -> int {{
{body}
        return 0
    }}

    on use(player: Player) {{
        running = start with_arg(1)
    }}
}}
"
    )
}

/// A wait, or a call that waits, in the middle of an expression is refused at the
/// wait, wherever the middle is [W8].
#[test]
fn a_wait_inside_an_expression_is_refused() {
    // Lines are counted from the script's first; `go`'s body starts on line 33.
    for (what, body, at) in [
        (
            "a branch of a value `if`",
            "        let x = if presses > 1 { slow() } else { 0 }",
            "33:34 P0811",
        ),
        (
            "a statement in a branch of a value `if`",
            "        let x = if presses > 1 {\n            let y = slow()\n            y\n        } else { 0 }",
            "34:21 P0811",
        ),
        (
            "a struct literal",
            "        let p = Pair(a: slow(), b: 1)",
            "33:25 P0811",
        ),
        ("a field's base", "        stage = make().a", "33:17 P0811"),
        (
            "an arm of a `match` that is itself an operand",
            "        let x = 1 + match mode {\n            .a => slow()\n            .b => 2\n        }",
            "34:19 P0811",
        ),
        (
            "the way out of a `??`",
            "        let x = risky() ?? return slow()",
            "33:35 P0811",
        ),
        ("an operand", "        let x = slow() + 1", "33:17 P0811"),
        (
            "a condition",
            "        if slow() > 1 { stage = 1 }",
            "33:12 P0811",
        ),
        (
            "a loop's item",
            "        for n in [slow(), 2] { stage = n }",
            "33:19 P0811",
        ),
    ] {
        assert_eq!(first_error(&waits_in(body)), at, "{what}");
    }
}

/// Where a wait may stand still builds: a statement of its own, a `let`, an
/// assignment, a `return`, and the same inside a `match` arm or a race's arm at a
/// statement's top.
#[test]
fn a_wait_at_the_top_of_a_statement_is_allowed() {
    compile(&waits_in(
        "        slow()
        let x = slow()
        stage = slow()
        stage += slow()
        match mode {
            .a => { stage = slow() }
            .b => { wait 1s }
        }
        let y = match mode {
            .a => slow()
            .b => 2
        }
        if presses > 2 {
            return slow()
        }",
    ));
}

/// A call that waits in a `start`'s arguments is refused too [W8 c].
#[test]
fn a_wait_in_a_starts_arguments_is_refused() {
    let src = waits_in("").replace("start with_arg(1)", "start with_arg(slow())");
    let c = check(&src);
    assert!(c.compiled.is_none(), "it built");
    assert!(
        c.diagnostics.iter().any(|d| d.is_error()),
        "{}",
        render(&src, &c.diagnostics)
    );
}
