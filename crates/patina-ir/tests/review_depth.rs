//! Review finding S6, lowering half (call K): code nested as deep as the parser
//! allows lowers on a stage's share of the compiler's stack (`STAGE_STACK`, 4 MiB; 1 MiB
//! until 2026-11-21) in a debug build.
//!
//! Lowering used to overflow that stack at 30 chained `+` terms: one function held
//! the locals of every kind of expression. Each kind of expression and statement is
//! now lowered by a function of its own, so going a level deeper costs the frame of
//! one small dispatcher and of the one kind in hand.
//!
//! The front end (parser, items, checker) runs on a large stack here; it has its
//! own tests. What runs on [`STACK`] bytes is everything `patina-ir` does to a
//! body: the wait-placement rule, the liveness analysis of a function that waits,
//! lowering, taking the function into a module (renumbering), the verifier, the
//! printer, and dropping it all. A regression is a stack overflow, which ends the
//! test process, so this file is its own test binary.
//!
//! `PATINA_DEPTH_STACK_KB=<n>` runs it on another stack, to measure; the numbers
//! are in the report of the 2026-11-11 review (`specs/pt-ir.report.md`).

mod support;

use crate::support::typed;
use patina_interp::front::{ASSETS, Typed};
use patina_sema::Assets;
use patina_syntax::{MAX_NESTING, parse_file};

/// The stack lowering must fit in: a quarter of the stack every host gives the compiler
/// (`patina_syntax::STAGE_STACK`, 4 MiB; 1 MiB until
/// 2026-11-21, `specs/compiler-depth.md`).
const STACK: usize = patina_syntax::STAGE_STACK;

/// How deep the shapes whose levels are one per repeat nest: just under
/// [`MAX_NESTING`], leaving the levels a body and a statement already use.
const DEEP: usize = MAX_NESTING - 6;

fn component(body: &str, waits: bool) -> String {
    let (go, start) = if waits {
        (
            format!("    fn go() {{\n        {body}\n    }}\n"),
            "running = start go()".to_string(),
        )
    } else {
        (String::new(), body.to_string())
    };
    format!(
        "enum Phase {{ a, b }}
struct P {{
    a: int
    fn plus(x: int) -> int {{ return a + x }}
}}
component Deep {{
    var n = 0
    var phase = Phase.a
    var flag = false
    var running: Task? = none
    fn id(x: int) -> int {{ return x }}
{go}    on use(user: Player) {{
        {start}
    }}
}}
"
    )
}

fn stack() -> usize {
    std::env::var("PATINA_DEPTH_STACK_KB")
        .ok()
        .and_then(|kb| kb.parse::<usize>().ok())
        .map_or(STACK, |kb| kb * 1024)
}

/// Check `src` on a large stack, then run every stage of `patina-ir` on the small
/// one.
fn lowers(name: &str, src: String) {
    let front = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || typed(&src, &Assets::parse(ASSETS)))
        .expect("a thread")
        .join()
        .expect("the front end");
    assert!(
        front.diagnostics.iter().all(|d| !d.is_error()),
        "{name}: {:?}",
        front.diagnostics.first()
    );
    let name = name.to_string();
    std::thread::Builder::new()
        .stack_size(stack())
        .spawn(move || small(&name, front))
        .expect("a thread")
        .join()
        .expect("lowering fits its stack");
}

fn small(name: &str, front: Typed) {
    // `PATINA_DEPTH_ONLY=lower|verify|print|copy` runs one stage after lowering,
    // to measure it (with lowering) alone.
    let only = std::env::var("PATINA_DEPTH_ONLY").unwrap_or_default();
    let stage = |s: &str| only.is_empty() || only == s;
    // `place`, `slots`, `analyze` and `body` run one step of lowering alone.
    if ["place", "slots", "analyze", "body"].contains(&only.as_str()) {
        let names = patina_ir::lower::Names::of(&front.prelude, &front.components, &front.amounts);
        let index = patina_syntax::LineIndex::new(&front.src);
        for (ci, body, resumable) in &front.bodies {
            match only.as_str() {
                "place" => assert!(patina_ir::suspend::misplaced_site(&body.stmts).is_none()),
                "slots" => drop(patina_ir::suspend::slots(&body.stmts)),
                "analyze" => drop(patina_ir::suspend::analyze(body, &names)),
                _ => {
                    let layout = patina_ir::frame::layout(&front.components[*ci]);
                    let l =
                        patina_ir::lower::lower_body(body, &layout, &index, 0, *resumable, &names);
                    std::mem::forget(l);
                }
            }
        }
        std::mem::forget(front);
        return;
    }
    let checked = front.lower();
    let c = checked
        .compiled
        .unwrap_or_else(|| panic!("{name}: {:?}", checked.diagnostics.first()));
    for b in &c.bodies {
        if stage("verify") {
            // Lowered code still has its host instructions.
            patina_ir::verify::verify_function(&b.lowered.function, false)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        if stage("print") {
            assert!(!patina_ir::print::function(&b.lowered.function).is_empty());
        }
    }
    if stage("copy") {
        // What taking a lowered function into a module does to it. (Comparing
        // or hashing generated code is not on the build's path, and a derived
        // `==` costs over a KiB a level.)
        let copy = c.module.clone();
        drop(copy);
    }
    if only.is_empty() {
        drop(c);
    } else {
        // Measuring one stage: the drop is not it.
        std::mem::forget(c);
    }
}

fn deep(name: &str, body: String, waits: bool) {
    lowers(name, component(&body, waits));
}

/// The same for the deepest `shape(k)` the parser takes: the shapes whose levels
/// are not one per repeat find their own depth.
fn deepest(name: &str, waits: bool, shape: impl Fn(usize) -> String) {
    let fits = |k: usize| {
        let src = component(&shape(k), waits);
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(move || parse_file(&src).errors.is_empty())
            .expect("a thread")
            .join()
            .expect("the parser")
    };
    let (mut lo, mut hi) = (1, MAX_NESTING);
    assert!(fits(lo), "{name}");
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    assert!(lo >= MAX_NESTING / 4, "{name}: only {lo} deep");
    lowers(name, component(&shape(lo), waits));
}

#[test]
fn a_sum_of_many_terms() {
    deep("sum", format!("n = {}", vec!["n"; DEEP].join(" + ")), false);
}

#[test]
fn a_sum_of_sixty_terms_as_the_review_found_it() {
    deep(
        "sum 60",
        format!("n = {}", vec!["1"; 60].join(" + ")),
        false,
    );
}

#[test]
fn a_condition_of_many_clauses() {
    deep(
        "and",
        format!("if {} {{ n = 1 }}", vec!["n > 0"; DEEP / 2].join(" && ")),
        false,
    );
}

#[test]
fn nested_parentheses() {
    deep(
        "parens",
        format!("n = {}n{}", "(".repeat(DEEP), ")".repeat(DEEP)),
        false,
    );
}

#[test]
fn a_sum_nested_to_the_right() {
    deepest("right sum", false, |k| {
        format!("n = {}n{}", "n + (".repeat(k), ")".repeat(k))
    });
}

#[test]
fn nested_calls() {
    deep(
        "calls",
        format!("n = {}n{}", "id(".repeat(DEEP), ")".repeat(DEEP)),
        false,
    );
}

#[test]
fn nested_negations() {
    deep("not", format!("flag = {}flag", "!".repeat(DEEP)), false);
}

#[test]
fn a_chain_of_else_ifs() {
    let mut s = String::from("if n == 0 { n = 1 }");
    for i in 1..DEEP {
        s.push_str(&format!(" else if n == {i} {{ n = 1 }}"));
    }
    deep("else if", s, false);
}

#[test]
fn nested_ifs() {
    deep(
        "if",
        format!("{}n = 1{}", "if n > 0 { ".repeat(DEEP), " }".repeat(DEEP)),
        false,
    );
}

#[test]
fn nested_if_values() {
    deepest("if value", false, |k| {
        format!(
            "n = {}1{}",
            "(if n > 0 { ".repeat(k),
            " } else { 0 })".repeat(k)
        )
    });
}

#[test]
fn nested_matches() {
    deepest("match", false, |k| {
        format!(
            "n = {}1{}",
            "match phase { .a => ".repeat(k),
            "\n else => 0 }".repeat(k)
        )
    });
}

#[test]
fn nested_matches_with_blocks() {
    deepest("match block", false, |k| {
        format!(
            "{}n = 1{}",
            "match phase { .a => { ".repeat(k),
            " }\n else => {} }".repeat(k)
        )
    });
}

#[test]
fn nested_struct_literals() {
    deepest("struct", false, |k| {
        format!("n = {}n{}", "id(P(a: ".repeat(k), ").a)".repeat(k))
    });
}

#[test]
fn nested_calls_on_a_struct() {
    deepest("struct method", false, |k| {
        format!("n = {}n{}", "P(a: 1).plus(".repeat(k), ")".repeat(k))
    });
}

#[test]
fn nested_if_lets() {
    deepest("if let", false, |k| {
        format!(
            "let m: int? = 1
{}n = x{}",
            "if let x = m { ".repeat(k),
            " }".repeat(k)
        )
    });
}

#[test]
fn nested_loops() {
    deep(
        "while",
        format!(
            "{}n = 1{}",
            "while n > 0 { ".repeat(DEEP),
            " }".repeat(DEEP)
        ),
        false,
    );
}

#[test]
fn nested_defers() {
    deepest("defer", false, |k| {
        format!("{}n = 1{}", "defer { ".repeat(k), " }".repeat(k))
    });
}

// ---- in a function that waits: the same shapes, with a wait at the bottom ----

#[test]
fn a_sum_in_a_function_that_waits() {
    deep(
        "sum, waiting",
        format!("n = {}\n        wait 1s", vec!["n"; DEEP].join(" + ")),
        true,
    );
}

#[test]
fn nested_ifs_around_a_wait() {
    deepest("if, waiting", true, |k| {
        format!("{}wait 1s{}", "if n > 0 { ".repeat(k), " }".repeat(k))
    });
}

#[test]
fn nested_loops_around_a_wait() {
    deepest("while, waiting", true, |k| {
        format!("{}wait 1s{}", "while n > 0 { ".repeat(k), " }".repeat(k))
    });
}

#[test]
fn nested_for_loops_around_a_wait() {
    deepest("for, waiting", true, |k| {
        format!(
            "{}wait 1s{}",
            "for i in [n, 2] { ".repeat(k),
            " }".repeat(k)
        )
    });
}

#[test]
fn nested_matches_around_a_wait() {
    deepest("match block, waiting", true, |k| {
        format!(
            "{}wait 1s{}",
            "match phase { .a => { ".repeat(k),
            " }\n else => {} }".repeat(k)
        )
    });
}

#[test]
fn nested_races() {
    deepest("race", true, |k| {
        format!(
            "{}wait 1s{}",
            "wait first { 1s => { ".repeat(k),
            " }\n 2s => {} }".repeat(k)
        )
    });
}

#[test]
fn nested_if_lets_around_a_wait() {
    deepest("if let, waiting", true, |k| {
        format!(
            "let m: int? = 1
{}wait 1s{}",
            "if let x = m { ".repeat(k),
            " }".repeat(k)
        )
    });
}
