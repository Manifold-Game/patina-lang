//! Rung 9 (the tower defense): what the tree parser reads that it did not.
//!
//! - `on every 0.5s`, `on every 1 / fire_rate`: a timer and how often [T5].
//! - `2/s`: a rate, one token [T5].
//! - `1..20` after `for … in`, looser than arithmetic [T4].
//! - `foe => foe.Health.current`, `(a, b) => a + b`: closures [T2].
//! - What is not built yet says so where it stands: indexing. (`until`, `down_to`
//!   and `step` are operators since lang-core-1.)

use patina_syntax::{Parse, SyntaxKind as K, ast, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

/// The first error's words, and the text it stands on.
fn first_error(src: &str) -> (String, String) {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src, "every byte is kept");
    let e = p
        .errors
        .first()
        .unwrap_or_else(|| panic!("no error in\n{src}"));
    (
        e.message.clone(),
        src[e.range.start as usize..e.range.end as usize].to_string(),
    )
}

fn exprs(p: &Parse) -> Vec<ast::Expr<'_>> {
    p.tree
        .descendants()
        .into_iter()
        .filter_map(ast::Expr::cast)
        .collect()
}

fn closures(p: &Parse) -> Vec<(Vec<String>, String)> {
    exprs(p)
        .into_iter()
        .filter_map(|e| match e.kind() {
            ast::ExprKind::Closure { params, body } => Some((
                params.iter().map(|t| t.text.clone()).collect(),
                body.map(|b| b.0.text().trim().to_string())
                    .unwrap_or_default(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn the_examples_scripts_parse() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/scripts/04-tower-defense");
    for name in [
        "tower.pta",
        "enemy.pta",
        "waves.pta",
        "mistakes/t1.pta",
        "mistakes/t2.pta",
        "mistakes/t3.pta",
        "mistakes/t4.pta",
    ] {
        let src = std::fs::read_to_string(dir.join(name)).unwrap();
        let p = parse_file(&src);
        assert_eq!(p.tree.text(), src, "{name}");
        assert!(p.errors.is_empty(), "{name}: {:?}", p.errors);
    }
}

#[test]
fn a_timer_is_a_handler_with_how_often() {
    let p = clean(
        "component Tower {\n    on every 1 / fire_rate {\n        fire()\n    }\n    on every 0.5s { }\n    on use() { }\n}\n",
    );
    let handlers: Vec<_> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Handler::cast)
        .collect();
    let seen: Vec<(Vec<&str>, Option<String>)> = handlers
        .iter()
        .map(|h| {
            (
                h.event().iter().map(|t| t.text.as_str()).collect(),
                h.interval().map(|e| e.0.text().trim().to_string()),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (vec!["every"], Some("1 / fire_rate".to_string())),
            (vec!["every"], Some("0.5s".to_string())),
            (vec!["use"], None),
        ]
    );
    assert!(handlers.iter().all(|h| h.body().is_some()));
}

#[test]
fn a_timer_with_nothing_after_every_says_what_is_missing() {
    let (message, at) = first_error("component C {\n    on every {\n    }\n}\n");
    assert_eq!(message, "expected how often after `every`, such as `0.5s`");
    assert_eq!(at, "{");
}

/// An event of a needed component may still be called `every`: `on clock.every`
/// is not a timer, and neither is a member reached through one.
#[test]
fn every_as_a_name_is_still_a_name() {
    let p = clean("component C {\n    on every.thing { }\n}\n");
    let h = p
        .tree
        .descendants()
        .into_iter()
        .find_map(ast::Handler::cast)
        .unwrap();
    let words: Vec<&str> = h.event().iter().map(|t| t.text.as_str()).collect();
    assert_eq!(words, ["every", "thing"]);
    assert!(h.interval().is_none());
}

#[test]
fn a_rate_is_one_token() {
    let p = clean(
        "component C {\n    let fire_rate = 2/s\n    let slow = 0.5/s\n    let speed = 18m/s\n    on use() { let x = 2 / s\n let y = 2/sec }\n}\n",
    );
    let literals: Vec<(K, String)> = exprs(&p)
        .into_iter()
        .filter_map(|e| match e.kind() {
            ast::ExprKind::Literal(t) => Some((t.kind, t.text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        literals,
        [
            (K::Quantity, "2/s".to_string()),
            (K::Quantity, "0.5/s".to_string()),
            (K::Quantity, "18m/s".to_string()),
            // Spaced out, or over a longer word, it is a division.
            (K::Int, "2".to_string()),
            (K::Int, "2".to_string()),
        ]
    );
}

#[test]
fn a_range_binds_looser_than_arithmetic() {
    let p = clean(
        "component C {\n    fn run() {\n        for i in 1..5 + number * 2 { }\n        for n in 1..wave_count { }\n        for k in 1..(a + b) { }\n    }\n}\n",
    );
    let lists: Vec<String> = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::ForStmt)
        .map(|n| {
            let list = n.nodes().find_map(ast::Expr::cast).unwrap();
            match list.kind() {
                ast::ExprKind::Binary { lhs, op, rhs } => format!(
                    "{} {} {}",
                    lhs.unwrap().0.text().trim(),
                    op.text,
                    rhs.unwrap().0.text().trim()
                ),
                other => panic!("{other:?}"),
            }
        })
        .collect();
    assert_eq!(
        lists,
        ["1 .. 5 + number * 2", "1 .. wave_count", "1 .. (a + b)"]
    );
}

/// A comparison of two sums still reads as it did: the range's level sits between
/// comparing and adding, and moved neither.
#[test]
fn arithmetic_and_comparisons_read_as_before() {
    let p = clean("component C {\n on use() {\n  let x = 1 + 2 * 3 == 7 && a - b < c\n }\n}\n");
    let let_stmt = p
        .tree
        .descendants()
        .into_iter()
        .find(|n| n.kind == K::LetStmt)
        .unwrap();
    let top = ast::Expr::cast(let_stmt.node(K::BinaryExpr).unwrap()).unwrap();
    let ast::ExprKind::Binary { lhs, op, rhs } = top.kind() else {
        panic!()
    };
    assert_eq!(op.text, "&&");
    assert_eq!(lhs.unwrap().0.text().trim(), "1 + 2 * 3 == 7");
    assert_eq!(rhs.unwrap().0.text().trim(), "a - b < c");
}

/// The other ways to count are operators at `..`'s level, left to right, and `in`
/// is a comparison (lang-core-1, T4): `0..100 step 10` is `(0..100) step 10`, and
/// `wave in 15..20` is `wave in (15..20)`.
#[test]
fn the_other_ways_to_count_are_operators() {
    for (src, want) in [
        ("for i in 0 until n { }", "0 until n"),
        ("for i in 3 down_to 1 { }", "3 down_to 1"),
        ("for i in 0..100 step 10 { }", "(0 .. 100) step 10"),
        ("for i in 10 down_to 0 step 2 { }", "(10 down_to 0) step 2"),
        ("let a = wave in 15..20", "wave in (15 .. 20)"),
        ("let a = n + 1 until m * 2", "(n + 1) until (m * 2)"),
    ] {
        let p = clean(&format!("component C {{\n fn f() {{\n  {src}\n }}\n}}\n"));
        let top = p
            .tree
            .descendants()
            .into_iter()
            .filter(|n| n.kind == K::BinaryExpr)
            .map(|n| ast::Expr::cast(n).unwrap())
            .max_by_key(|e| e.range().len())
            .unwrap();
        assert_eq!(grouped(top), want, "{src}");
    }
    // Comparisons don't chain, `in` included.
    let (message, _) = first_error("component C {\n fn f() {\n  let a = x < y in 1..2\n }\n}\n");
    assert_eq!(message, "comparisons don't chain: use `&&` between them");
}

/// An expression with its binary operands in brackets, outermost bare.
fn grouped(e: ast::Expr<'_>) -> String {
    fn inner(e: ast::Expr<'_>) -> String {
        match e.kind() {
            ast::ExprKind::Binary { .. } => format!("({})", grouped(e)),
            _ => e.0.text().trim().to_string(),
        }
    }
    match e.kind() {
        ast::ExprKind::Binary {
            lhs: Some(l),
            op,
            rhs: Some(r),
        } => format!("{} {} {}", inner(l), op.text, inner(r)),
        _ => e.0.text().trim().to_string(),
    }
}

#[test]
fn a_closure_is_its_names_and_what_it_gives() {
    let p = clean(
        "component C {\n    on use() {\n        let a = foes.max_by(foe => foe.PathFollower.progress)\n        let b = pairs.any((x, y) => x + y > 3)\n        let c = foes.filter(by: f => f.Health.current > hurt, 2)\n    }\n}\n",
    );
    assert_eq!(
        closures(&p),
        [
            (
                vec!["foe".to_string()],
                "foe.PathFollower.progress".to_string()
            ),
            (
                vec!["x".to_string(), "y".to_string()],
                "x + y > 3".to_string()
            ),
            // It runs to the end of its argument, and no further.
            (vec!["f".to_string()], "f.Health.current > hurt".to_string()),
        ]
    );
    // The call after it still has its second argument.
    let calls: Vec<usize> = exprs(&p)
        .into_iter()
        .filter_map(|e| match e.kind() {
            ast::ExprKind::Call { args, .. } => Some(args.len()),
            _ => None,
        })
        .collect();
    assert_eq!(calls, [1, 1, 2]);
}

/// A closure is read wherever a value is, so the checker can say where one may
/// stand; a parenthesised value is not mistaken for one.
#[test]
fn a_closure_is_read_wherever_a_value_is() {
    let p = clean(
        "component C {\n    on use() {\n        let f = x => x + 1\n        let g = (x) + 1\n        let h = (a)\n    }\n}\n",
    );
    assert_eq!(closures(&p), [(vec!["x".to_string()], "x + 1".to_string())]);
}

/// `=>` already means two other things: a `match` arm and a `wait first` arm.
/// Neither is a closure, and a closure inside either is still one.
#[test]
fn an_arm_is_not_a_closure() {
    let p = clean(
        "component C {\n    fn pick() {\n        let target = match aim {\n            .first => foes.max_by(foe => foe.progress)\n            .nearest => foes.first\n        }\n        wait first {\n            stopped => { }\n            until done => { }\n            5s => { }\n            near(foes.any(f => f.close)) => { }\n        }\n    }\n}\n",
    );
    assert_eq!(
        closures(&p),
        [
            (vec!["foe".to_string()], "foe.progress".to_string()),
            (vec!["f".to_string()], "f.close".to_string()),
        ]
    );
    let arms = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::RaceArm)
        .count();
    assert_eq!(arms, 4);
}

/// Indexing is read since rung 10 (a map's `listings[id]`, A5): that a list cannot be
/// indexed is the checker's to say now, with the same words at the same `[`
/// (`patina-sema`'s `auction_sema.rs`). Here only that it parses.
#[test]
fn indexing_parses() {
    let p = clean("component C {\n    on use() {\n        let x = foes[2]\n    }\n}\n");
    assert!(
        exprs(&p)
            .iter()
            .any(|e| matches!(e.kind(), ast::ExprKind::Index { .. }))
    );
    // A list written out after `for … in` is still a list.
    clean("component C {\n    on use() {\n        for n in [3, 2, 1] { }\n    }\n}\n");
}
