//! Review 2026-11-11, SY1: nesting has a limit, and nothing in this crate overflows the
//! stack on any input.
//!
//! The parser used to descend without a limit, and the tree dropped, cloned and walked
//! itself by recursion, so 1,400 nested parentheses killed the process in the parser
//! and a 3,000-term sum (which a loop parses) killed it when the tree was dropped.
//!
//! Everything here runs on a thread with [`STACK`] bytes of stack, in whatever profile
//! the tests are built with (a debug build by default): the parser, every walk, clone,
//! compare, `Debug` and the drop. A regression is a stack overflow, which ends the test
//! process, so this file is its own test binary.

use patina_syntax::{
    MAX_NESTING, MAX_TREE_DEPTH, Parse, SyntaxElement, SyntaxKind as K, SyntaxNode, parse_file,
};

/// The stack the tests run on: a quarter of the stack every host gives the compiler
/// (`patina_syntax::STAGE_STACK`, 4 MiB; 1 MiB until
/// 2026-11-21, `specs/compiler-depth.md`). Measured on 2026-11-12, debug build,
/// x86-64 Windows: every test here passed on 288 KiB, the deepest shape (nested
/// `match`) overflowing 256 KiB; the parser needs 601 KiB on text in text 254 deep
/// (`depth-probe`, 2026-11-21). `PATINA_NESTING_STACK_KB` overrides it, to measure.
const STACK: usize = patina_syntax::STAGE_STACK;

/// Call K: code may nest 256 levels.
const LIMIT: usize = 256;

#[test]
fn the_limit_is_the_one_decided() {
    assert_eq!(MAX_NESTING, LIMIT);
    assert_eq!(MAX_TREE_DEPTH, 3 * LIMIT + 16);
    for kind in [
        K::Block,
        K::ElseBranch,
        K::Literal,
        K::BinaryExpr,
        K::CallExpr,
    ] {
        assert!(kind.nests(), "{kind:?}");
    }
    for kind in [
        K::IfStmt,
        K::ArgList,
        K::Arg,
        K::ExprStmt,
        K::Error,
        K::Handler,
    ] {
        assert!(!kind.nests(), "{kind:?}");
    }
}

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    let stack = std::env::var("PATINA_NESTING_STACK_KB")
        .ok()
        .and_then(|kb| kb.parse::<usize>().ok())
        .map_or(STACK, |kb| kb * 1024);
    std::thread::Builder::new()
        .stack_size(stack)
        .spawn(f)
        .expect("a thread")
        .join()
        .expect("the test passes");
}

/// The rule, written out again here so the test does not lean on the crate's own
/// count: one level for each expression node, block and `else` branch on the way down.
fn nests(kind: K) -> bool {
    matches!(
        kind,
        K::Literal
            | K::NameRef
            | K::ParenExpr
            | K::PrefixExpr
            | K::BinaryExpr
            | K::FieldExpr
            | K::CallExpr
            | K::IfExpr
            | K::TryExpr
            | K::MatchExpr
            | K::DotCase
            | K::WaitExpr
            | K::StartExpr
            | K::ListExpr
            | K::OptFieldExpr
            | K::Block
            | K::ElseBranch
    )
}

/// The deepest nesting and the most ancestors of any node, found with a loop.
fn depths(tree: &SyntaxNode) -> (usize, usize) {
    let (mut nesting, mut raw) = (0, 0);
    let mut work = vec![(tree, 0usize, 0usize)];
    while let Some((node, n, r)) = work.pop() {
        let n = n + nests(node.kind) as usize;
        nesting = nesting.max(n);
        raw = raw.max(r);
        for c in &node.children {
            if let SyntaxElement::Node(child) = c {
                work.push((child, n, r + 1));
            }
        }
    }
    (nesting, raw)
}

/// Parse, check what holds for every input, and use every recursive-looking thing the
/// tree offers. Returns the errors.
fn survive(src: &str) -> Vec<String> {
    let p: Parse = parse_file(src);
    assert_eq!(p.tree.text(), src, "the tree's text is not the input");
    let (nesting, raw) = depths(&p.tree);
    assert!(nesting <= LIMIT, "nesting {nesting} is over the limit");
    assert!(raw <= 3 * LIMIT + 16, "a node has {raw} ancestors");
    // The crate's own counts say the same.
    assert_eq!(p.tree.nesting_depth(), nesting);
    assert_eq!(p.tree.tree_depth(), raw);
    let nodes = p.tree.descendants().len();
    let tokens = p.tree.descendant_tokens().len();
    assert!(nodes >= 1 && tokens >= 1);
    let printed = format!("{:?}", p.tree);
    assert!(printed.starts_with("SourceFile"));
    let copy = p.clone();
    assert!(copy == p, "a copy differs from its original");
    drop(copy);
    p.errors.into_iter().map(|e| e.message).collect()
}

/// `stmt` on its own line in a handler's body: one block deep before it starts.
fn in_body(stmt: &str) -> String {
    format!("component C {{\n    on use() {{\n        {stmt}\n    }}\n}}\n")
}

/// A shape that nests `n` times, as a statement.
type Shape = fn(usize) -> String;

fn nested(n: usize, open: &str, core: &str, close: &str) -> String {
    format!("{}{core}{}", open.repeat(n), close.repeat(n))
}

const SHAPES: &[(&str, Shape)] = &[
    ("parentheses", |n| {
        format!("x = {}", nested(n, "(", "1", ")"))
    }),
    ("lists", |n| format!("x = {}", nested(n, "[", "1", "]"))),
    ("calls in arguments", |n| {
        format!("x = {}", nested(n, "f(", "1", ")"))
    }),
    ("labelled arguments", |n| {
        format!("x = {}", nested(n, "f(a, to: ", "1", ")"))
    }),
    ("not", |n| format!("x = {}ok", "!".repeat(n))),
    ("minus", |n| format!("x = {}1", "- ".repeat(n))),
    ("try", |n| format!("x = {}f()", "try ".repeat(n))),
    ("a sum", |n| format!("x = a{}", " + a".repeat(n))),
    ("a sum over lines", |n| {
        format!("x = a{}", " +\n            a".repeat(n))
    }),
    ("and", |n| format!("x = a{}", " && a".repeat(n))),
    ("or else", |n| format!("x = a{}", " ?? a".repeat(n))),
    ("mixed operators", |n| {
        format!("x = a{}", " + a * a == a || a".repeat(n))
    }),
    ("fields", |n| format!("x = a{}", ".b".repeat(n))),
    ("optional fields", |n| format!("x = a{}", "?.b".repeat(n))),
    ("calls of calls", |n| format!("x = f{}", "()".repeat(n))),
    ("a method chain", |n| format!("x = a{}", ".b()".repeat(n))),
    ("a method chain over lines", |n| {
        format!("x = a{}", "\n            .b()".repeat(n))
    }),
    ("nested ifs", |n| nested(n, "if c {\n", "", "}\n")),
    ("nested whiles", |n| nested(n, "while c {\n", "", "}\n")),
    ("nested fors", |n| nested(n, "for i in l {\n", "", "}\n")),
    ("nested defers", |n| nested(n, "defer {\n", "", "}\n")),
    ("else ifs", |n| {
        format!("if c {{\n}}{}", " else if c {\n}".repeat(n))
    }),
    ("else blocks", |n| {
        nested(n, "if c {\n} else {\n", "", "}\n")
    }),
    ("ifs as values", |n| {
        format!("x = {}", nested(n, "if c { ", "1", " } else { 0 }"))
    }),
    ("ifs as assigned values", |n| {
        format!("x = {}", nested(n, "if c { y = ", "1", " } else { 0 }"))
    }),
    ("else ifs as values", |n| {
        format!(
            "x = if c {{ 1 }}{} else {{ 0 }}",
            " else if c { 1 }".repeat(n)
        )
    }),
    ("matches", |n| {
        format!(
            "x = {}",
            nested(n, "match v { .a => ", "1", ", else => 0 }")
        )
    }),
    ("matches with blocks", |n| {
        nested(n, "match v {\n.a => {\n", "", "}\nelse => {}\n}\n")
    }),
    ("or else return", |n| {
        format!("x = a{}", " ?? return a".repeat(n))
    }),
    ("or else fail", |n| {
        format!("x = a{}", " ?? fail a".repeat(n))
    }),
    ("races", |n| {
        nested(n, "wait first {\n1s => {\n", "", "}\n}\n")
    }),
    ("waits", |n| format!("x = {}f()", "wait ".repeat(n))),
    ("starts", |n| {
        format!("x = {}", nested(n, "start f(", "1", ")"))
    }),
    ("parentheses, then a sum", |n| {
        format!("x = {}{}", nested(n, "(", "1", ")"), " + 1".repeat(n))
    }),
    ("a sum in parentheses, repeated", |n| {
        format!("x = {}", nested(n, "(1 + ", "1", " + 1)"))
    }),
    ("if let", |n| nested(n, "if let v = f(g(1)) {\n", "", "}\n")),
];

const COUNTS: &[usize] = &[
    1, 2, 3, 50, 100, 120, 126, 127, 128, 129, 200, 250, 251, 252, 253, 254, 255, 256, 257, 258,
    300, 600, 1000, 5000,
];

fn too_deep(errors: &[String]) -> bool {
    errors.len() == 1 && errors[0].contains("nested")
}

#[test]
fn every_shape_at_under_and_over_the_limit() {
    on_small_stack(|| {
        for (name, shape) in SHAPES {
            let mut over = false;
            for &n in COUNTS {
                let errors = survive(&in_body(&shape(n)));
                if errors.is_empty() {
                    assert!(!over, "{name}: {n} levels fit after fewer did not");
                } else {
                    assert!(
                        too_deep(&errors),
                        "{name} x {n}: not the one error about nesting: {errors:?}"
                    );
                    over = true;
                }
            }
            assert!(over, "{name}: 5000 levels were accepted");
            assert!(
                survive(&in_body(&shape(50))).is_empty(),
                "{name}: 50 levels were refused"
            );
        }
    });
}

/// The largest count of a shape that parses clean.
fn most(shape: Shape) -> usize {
    (1..400)
        .take_while(|&n| survive(&in_body(&shape(n))).is_empty())
        .last()
        .unwrap_or(0)
}

#[test]
fn where_the_limit_falls() {
    on_small_stack(|| {
        // A handler's body is one level and a name or number is one, so 254 remain.
        let shape = |name: &str| SHAPES.iter().find(|s| s.0 == name).expect("a shape").1;
        assert_eq!(most(shape("parentheses")), 254);
        assert_eq!(most(shape("a sum")), 254);
        assert_eq!(most(shape("fields")), 254);
        assert_eq!(most(shape("calls in arguments")), 254);
        assert_eq!(most(shape("not")), 254);
        // A chained call is a field and a call.
        assert_eq!(most(shape("a method chain")), 127);
        // The condition of the 255th `if` is 256 deep; its (empty) block too.
        assert_eq!(most(shape("nested ifs")), 255);
        assert_eq!(most(shape("else ifs")), 254);
        // An `if` that ends a branch is a statement: its block is the one level. The
        // deepest thing is the last `else`'s value, four below its `if`'s block.
        assert_eq!(most(shape("ifs as values")), 252);
        // An `if` used as a value is the `if` and its block.
        assert_eq!(most(shape("ifs as assigned values")), 126);
        // Wrapping counts what is already inside: 127 parentheses and then 127 `+`.
        assert_eq!(most(shape("parentheses, then a sum")), 127);
    });
}

#[test]
fn the_error_is_at_the_place_it_goes_too_deep() {
    on_small_stack(|| {
        let src = in_body(&format!("x = {}", nested(300, "(", "1", ")")));
        let p = parse_file(&src);
        assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
        // The 255th parenthesis is 256 deep; what it holds is too deep: its own code,
        // P0102 (2026-11-21), not a syntax error's.
        let at = src.find("x = (").unwrap() + 4 + 255;
        assert_eq!(p.errors[0].range.start as usize, at);
        assert_eq!(p.errors[0].code, patina_syntax::TOO_DEEP);
        assert_eq!(patina_syntax::TOO_DEEP, "P0102");

        let src = in_body(&format!("x = a{}", " + a".repeat(300)));
        let p = parse_file(&src);
        assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
        // The 255th `+` would put the first `a` 257 deep.
        let at = src.match_indices('+').nth(254).unwrap().0;
        assert_eq!(p.errors[0].range.start as usize, at);
    });
}

#[test]
fn code_after_the_too_deep_part_is_still_read() {
    on_small_stack(|| {
        let deep = format!("x = {}", nested(400, "(", "1", ")"));
        let src = format!(
            "component C {{\n    on use() {{\n        {deep}\n        after()\n        {deep}\n    }}\n    on other() {{\n        nope += 1\n    }}\n}}\n"
        );
        let p = parse_file(&src);
        // Two places are too deep: two errors, and everything else is in the tree.
        assert_eq!(p.errors.len(), 2, "{:?}", p.errors);
        let nodes = p.tree.descendants();
        assert_eq!(nodes.iter().filter(|n| n.kind == K::Handler).count(), 2);
        let names: Vec<&str> = nodes
            .iter()
            .filter(|n| n.kind == K::NameRef)
            .filter_map(|n| n.tokens().next().map(|t| t.text.as_str()))
            .collect();
        assert!(
            names.contains(&"after") && names.contains(&"nope"),
            "{names:?}"
        );
    });
}

#[test]
fn a_hundred_thousand_levels_of_each_kind() {
    on_small_stack(|| {
        let n = 100_000;
        for name in [
            "parentheses",
            "lists",
            "calls in arguments",
            "not",
            "a sum",
            "fields",
            "calls of calls",
            "a method chain",
            "nested ifs",
            "else ifs",
            "ifs as values",
            "matches",
            "or else return",
            "parentheses, then a sum",
        ] {
            let shape = SHAPES.iter().find(|s| s.0 == name).expect("a shape").1;
            let errors = survive(&in_body(&shape(n)));
            assert!(too_deep(&errors), "{name}: {errors:?}");
        }
        // Where the checker does not look: a parameter's default, from no depth at all.
        let errors = survive(&format!(
            "enum E {{ a(x: int = {}) }}\n",
            nested(n, "(", "1", ")")
        ));
        assert!(too_deep(&errors), "{errors:?}");
        let errors = survive(&format!("enum E {{ a(x: int = 1{}) }}\n", " + 1".repeat(n)));
        assert!(too_deep(&errors), "{errors:?}");
    });
}

#[test]
fn a_hundred_thousand_brackets_that_never_match() {
    on_small_stack(|| {
        let n = 100_000;
        for junk in [
            "(".repeat(n),
            ")".repeat(n),
            "[".repeat(n),
            "]".repeat(n),
            "{".repeat(n),
            "}".repeat(n),
            "if c {\n".repeat(n),
            "x = (\n".repeat(n),
            "f(".repeat(n),
            "a.".repeat(n),
            "- ".repeat(n),
            "\"{".repeat(n),
            "([{".repeat(n),
            ")]}".repeat(n),
            "} else {".repeat(n),
            "else if c { ".repeat(n),
            "match v { .a => ".repeat(n),
            "wait first { 1s => ".repeat(n),
        ] {
            // Whatever the errors are, the parser returns and the tree is sound.
            survive(&junk);
            survive(&in_body(&junk));
        }
    });
}
