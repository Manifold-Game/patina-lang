//! Review 2026-11-11, S6 (call K): code nested as deep as the parser allows checks on a
//! small stack.
//!
//! The checker used to overflow a 1 MiB stack at about 50 chained operators, 30 nested
//! calls or 200 `else if`s, with no diagnostic: one function held the locals of every
//! kind of expression, about 20 KiB a level in a debug build. Now each kind of
//! expression and statement is checked in a function of its own, diagnostics are built
//! out of line, and where the checker goes a level deeper it does so from a small
//! function that keeps only what it needs across the level.
//!
//! Everything here runs on a thread with [`STACK`] bytes of stack, in whatever profile
//! the tests are built with (a debug build by default): the parser, the items, the
//! checker, the predicted pass, and the typed body's shift, clone, hash, compare and
//! drop, which the database does to every body. A regression is a stack overflow,
//! which ends the test process, so this file is its own test binary.
//!
//! Measured on 2026-11-19 (debug build, x86-64 Windows, rustc 1.96.1), the smallest
//! stack in KiB each shape passes on, in steps of 64, at the deepest the parser takes
//! (about 254 levels), for everything and for the checker alone
//! (`PATINA_DEPTH_ONLY=check`):
//!
//! | Shape | Everything | Checker alone |
//! |---|---|---|
//! | a sum, a condition, parentheses | 640, 320, 320 | 640, 320, 320 |
//! | nested calls of the component's own function | 832 | 832 |
//! | nested calls on a value (a host function) | 896 | 896 |
//! | nested calls on a struct | 896 | 896 |
//! | nested struct literals | 704 | 704 |
//! | `!` repeated | 832 | 832 |
//! | `else if` chain, nested `if`, nested `while` | 704, 704, 768 | 384, 704, 768 |
//! | nested `if let` | 960 | 960 |
//! | nested `if` values | 576 | 576 |
//! | nested `match` (arms that are values, arms that are blocks) | 768, 768 | 704, 768 |
//! | text in text (`"{"{"{n}"}"}"`, 240 deep) | 768 | 704 |
//!
//! So a level costs the checker between 1.3 and 3.8 KiB. The typed body's `clone` is
//! written out for the same reason (`thir.rs`): derived, it cost 1.9 KiB a level by
//! itself, and a `match`'s arms are cloned but for their value out of line. The shape
//! with the least room is nested `if let` (`stmt`, `if_let_stmt` and `block` a level):
//! 64 KiB to spare; calls on a value or a struct have 128 KiB.
//!
//! A Linux run can pass where Windows overflows, so only a Windows run shows a
//! regression here for certain: between 2026-11-14 and 2026-11-19 the compiler was
//! tested on Linux alone, where this file passed, while on Windows nested matches and
//! calls on a struct came to need 1152 KiB (a whole `Arm` and two values
//! held a level of a match, a host call's parameters a level of every member call, and
//! the clone's dispatch grown with every new kind). Run this file on Windows after a
//! change to the checker or to the typed tree's clone.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use patina_manifold::dialect::ManifoldDialect;
use patina_manifold::dialect::predict::{BodyIn, Which};
use patina_sema::{Assets, BodySyntax, CheckCx, ItemCx, check_body, file_items};
use patina_syntax::{MAX_NESTING, ast, parse_file};

/// Manifold's surface profile: the words the sources here are written in.
fn surface() -> patina_sema::surface::SurfaceProfile {
    patina_sema::surface::SurfaceProfile::parse(include_str!("../prelude/surface.json"))
        .expect("Manifold's surface profile reads")
}

/// The stack the checker must fit in, with the parser's tree on it: a quarter of the stack
/// every host gives the compiler (`patina_syntax::STAGE_STACK`, 4 MiB; 1 MiB until
/// 2026-11-21, `specs/compiler-depth.md`).
/// `PATINA_DEPTH_STACK_KB` overrides it, to measure.
const STACK: usize = patina_syntax::STAGE_STACK;

/// How deep the shapes below nest: just under [`MAX_NESTING`], leaving the levels a
/// handler's body and a statement already use.
const DEEP: usize = MAX_NESTING - 6;

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    let stack = std::env::var("PATINA_DEPTH_STACK_KB")
        .ok()
        .and_then(|kb| kb.parse::<usize>().ok())
        .map_or(STACK, |kb| kb * 1024);
    std::thread::Builder::new()
        .stack_size(stack)
        .spawn(f)
        .expect("a thread")
        .join()
        .expect("the thread ends");
}

/// Check `src` (one component) through every stage the checker has, with Manifold's
/// rules, and give the number of errors.
fn check(src: &str) -> usize {
    let (mut p, diags) = patina_sema::prelude::read(
        "host event use(user: Entity) = \"Entity.interacted\"\n\
         host fn Player.tell(message: text) = \"Player.tell\"\n\
         host fn Player.echo(message: text) -> text = \"Player.echo\"\n",
        &surface(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    let parse = parse_file(src);
    assert!(
        parse.errors.is_empty(),
        "the shape is within the parser's limit: {:?}",
        parse.errors.first()
    );
    let declared = patina_sema::prelude::declare_types(&mut p, &[("scripts/t.pta", &parse.tree)]);
    assert!(declared.is_empty(), "{declared:?}");
    let assets = Assets::default();
    let items = file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src,
            amounts: &[],
            file: "",
            dialect: &patina_manifold::dialect::ManifoldDialect,
        },
    );
    let mut errors = items.diagnostics.iter().filter(|d| d.is_error()).count();
    let sf = ast::SourceFile::cast(&parse.tree).unwrap();
    let cx = CheckCx {
        components: &items.components,
        prelude: &p,
        assets: &assets,
        amounts: &[],
        dialect: &ManifoldDialect,
    };
    let mut bodies = Vec::new();
    for (ci, (sig, comp)) in items
        .components
        .iter()
        .zip(
            patina_sema::surface::Words(&surface())
                .items(sf, patina_sema::surface::KindClass::Attached),
        )
        .enumerate()
    {
        let members: Vec<_> = comp.members().collect();
        for (hi, h) in sig.handlers.iter().enumerate() {
            let ast::Member::Handler(syntax) = members[h.member_index] else {
                panic!()
            };
            let checked = check_body(cx, ci, BodySyntax::Handler(hi, syntax));
            errors += checked.diagnostics.iter().filter(|d| d.is_error()).count();
            bodies.push((ci, Which::Handler(hi), checked.body));
        }
        for (fi, f) in sig.fns.iter().enumerate() {
            let ast::Member::Fn(syntax) = members[f.member_index] else {
                continue;
            };
            let checked = check_body(cx, ci, BodySyntax::Fn(fi, syntax));
            errors += checked.diagnostics.iter().filter(|d| d.is_error()).count();
            bodies.push((ci, Which::Fn(fi), checked.body));
        }
    }
    // `PATINA_DEPTH_ONLY=check` stops here, to measure the checker alone.
    if std::env::var("PATINA_DEPTH_ONLY").as_deref() == Ok("check") {
        return errors;
    }
    // What the database does to every body: shift it, clone it, hash it, compare it.
    for (_, _, body) in &bodies {
        let moved = body.shifted(1);
        let back = moved.shifted(-1);
        assert!(back == *body);
        let mut h = DefaultHasher::new();
        back.clone().hash(&mut h);
        let _ = h.finish();
    }
    let ins: Vec<BodyIn<'_>> = bodies
        .iter()
        .map(|(ci, which, body)| BodyIn {
            component: *ci,
            which: *which,
            body,
            file: "scripts/t.pta",
        })
        .collect();
    let texts: BTreeMap<String, String> = [("scripts/t.pta".to_string(), src.to_string())].into();
    let (d, _, _) =
        patina_manifold::dialect::predict::check(&items.components, &p, "game", &ins, &texts);
    errors + d.len()
}

fn component(body: &str) -> String {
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
    fn id(x: int) -> int {{ return x }}
    on use(user: Player) {{
        {body}
    }}
}}
"
    )
}

fn deep(name: &'static str, body: String) {
    on_small_stack(move || {
        let errors = check(&component(&body));
        assert_eq!(errors, 0, "{name}");
    });
}

/// The same for the deepest `shape(k)` the parser takes: the shapes whose levels
/// are not one per repeat find their own depth.
fn deepest(name: &'static str, shape: impl Fn(usize) -> String + Send + 'static) {
    on_small_stack(move || {
        let fits = |k: usize| parse_file(&component(&shape(k))).errors.is_empty();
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
        let errors = check(&component(&shape(lo)));
        assert_eq!(errors, 0, "{name} at {lo}");
    });
}

#[test]
fn a_sum_of_many_terms() {
    deep("sum", format!("n = {}", vec!["n"; DEEP].join(" + ")));
}

#[test]
fn a_condition_of_many_clauses() {
    deep(
        "and",
        format!("if {} {{ n = 1 }}", vec!["n > 0"; DEEP / 2].join(" && ")),
    );
}

#[test]
fn nested_parentheses() {
    deep(
        "parens",
        format!("n = {}n{}", "(".repeat(DEEP), ")".repeat(DEEP)),
    );
}

#[test]
fn nested_calls() {
    deep(
        "calls",
        format!("n = {}n{}", "id(".repeat(DEEP), ")".repeat(DEEP)),
    );
}

#[test]
fn nested_negations() {
    deep("not", format!("flag = {}flag", "!".repeat(DEEP)));
}

#[test]
fn a_chain_of_else_ifs() {
    let mut s = String::from("if n == 0 { n = 1 }");
    for i in 1..DEEP {
        s.push_str(&format!(" else if n == {i} {{ n = 1 }}"));
    }
    deep("else if", s);
}

#[test]
fn nested_ifs() {
    deep(
        "if",
        format!("{}n = 1{}", "if n > 0 { ".repeat(DEEP), " }".repeat(DEEP)),
    );
}

#[test]
fn nested_if_values() {
    deepest("if value", |k| {
        format!(
            "n = {}1{}",
            "(if n > 0 { ".repeat(k),
            " } else { 0 })".repeat(k)
        )
    });
}

#[test]
fn nested_matches() {
    deepest("match", |k| {
        format!(
            "n = {}1{}",
            "match phase { .a => ".repeat(k),
            "\n else => 0 }".repeat(k)
        )
    });
}

#[test]
fn nested_matches_with_blocks() {
    deepest("match block", |k| {
        format!(
            "{}n = 1{}",
            "match phase { .a => { ".repeat(k),
            " }\n else => {} }".repeat(k)
        )
    });
}

#[test]
fn nested_calls_on_a_value() {
    deepest("method", |k| {
        format!(
            "user.tell({}\"x\"{})",
            "user.echo(".repeat(k),
            ")".repeat(k)
        )
    });
}

#[test]
fn nested_struct_literals() {
    deepest("struct", |k| {
        format!("n = {}n{}", "id(P(a: ".repeat(k), ").a)".repeat(k))
    });
}

#[test]
fn nested_calls_on_a_struct() {
    deepest("struct method", |k| {
        format!("n = {}n{}", "P(a: 1).plus(".repeat(k), ")".repeat(k))
    });
}

#[test]
fn nested_if_lets() {
    deepest("if let", |k| {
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
    );
}

/// `n` in text, in text, … `levels` deep: `"{"{"{n}"}"}"`.
fn text_in_text(levels: usize) -> String {
    let mut s = String::from("n");
    for _ in 0..levels {
        s = format!("\"{{{s}}}\"");
    }
    s
}

#[test]
fn text_inside_text() {
    // The inside of a `{…}` is parsed where it stands, counting on from the text it
    // is in (SY5, SY8; FL C33): text nested in text is as deep as it looks. The
    // checker once parsed each piece as if nothing were around it, so no limit held
    // through text.
    deep(
        "text in text",
        format!("user.tell({})", text_in_text(MAX_NESTING - 16)),
    );
    // The parser reads each `{…}` where it stands (FL C33), so the limit is its own:
    // one error where the text goes too deep, before the checker sees the file.
    on_small_stack(|| {
        let src = component(&format!("user.tell({})", text_in_text(2 * MAX_NESTING)));
        too_deep_once(&src);
    });
}

/// The parser's one error for `src`, where it goes too deep.
fn too_deep_once(src: &str) {
    let errors = parse_file(src).errors;
    assert_eq!(
        errors.len(),
        1,
        "one error where it goes too deep: {errors:?}"
    );
    assert!(
        errors[0].message.contains("nested more than"),
        "{:?}",
        errors[0]
    );
}

/// `inside` in `levels` pairs of parentheses.
fn in_parens(levels: usize, inside: &str) -> String {
    format!("{}{inside}{}", "(".repeat(levels), ")".repeat(levels))
}

/// Parentheses, in text, in parentheses.
fn parens_in_text_in_parens(levels: usize) -> String {
    let text = format!("\"{{{}}}\"", in_parens(levels, "n"));
    format!("user.tell({})", in_parens(levels, &text))
}

#[test]
fn deep_code_in_text_in_deep_code() {
    deep(
        "parentheses in text in parentheses",
        parens_in_text_in_parens(MAX_NESTING / 2 - 8),
    );
    on_small_stack(|| {
        let src = component(&parens_in_text_in_parens(MAX_NESTING - 8));
        too_deep_once(&src);
    });
}
