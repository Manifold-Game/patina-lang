//! Every bug the fuzz tests found, minimised, as a plain test (`docs/fuzzing.md`).

use patina_fuzz::exec;
use patina_fuzz::programs::Outcome;

/// `src`'s unit `L`'s `go`, run in the interpreter (optimised and not) and as
/// wasm: each answer of `want` the same on every path.
fn runs_to(src: &str, want: &[(&str, u64)]) {
    let names: Vec<String> = want.iter().map(|(n, _)| n.to_string()).collect();
    let expected = Outcome::Done(want.iter().map(|(n, v)| (n.to_string(), *v)).collect());
    let checked = patina_fuzz::stages::front().check(src);
    let Some(opt) = checked.compiled else {
        panic!(
            "does not check:\n{}",
            patina_interp::front::render(src, &checked.diagnostics)
        );
    };
    let plain = patina_ir::opt::without(|| patina_fuzz::stages::front().compile(src));
    assert_eq!(
        exec::interp(&opt, &names).unwrap(),
        expected,
        "the interpreter"
    );
    assert_eq!(
        exec::interp(&plain, &names).unwrap(),
        expected,
        "unoptimised"
    );
    assert_eq!(exec::wasm(&opt, &names).unwrap(), expected, "wasm");
    assert_eq!(
        exec::wasm(&plain, &names).unwrap(),
        expected,
        "wasm, unoptimised"
    );
}

/// A whole-number literal beside an exact division (`1 + a / b`) was refused with
/// P0304 ("on ints use `div`"): the literal asked the right side for an int.
#[test]
fn a_literal_beside_an_exact_division() {
    runs_to(
        "actor L {
    var of0 = 0.0
    var of1 = 0.0

    pub fn go() {
        let a = 7
        let b = 2
        of0 = 23 + (a / b)
        of1 = 1 - a / b
    }
}
",
        &[("of0", 26.5f64.to_bits()), ("of1", (-2.5f64).to_bits())],
    );
}

/// `f(text)` on a thread with `stack` bytes of stack.
fn on_stack(stack: usize, text: String, f: fn(&str) -> Result<(), String>) {
    std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || f(&text).unwrap())
        .unwrap()
        .join()
        .unwrap();
}

/// The retired recogniser went one call deeper for each `else if`: a chain of 16 374
/// overflowed the compiler's stack. The tree parser takes it too.
#[test]
fn a_long_else_if_chain() {
    let chain = format!("if a {{ }}{}", " else if a { }".repeat(20_000));
    on_stack(
        patina_syntax::COMPILER_STACK,
        chain,
        patina_fuzz::stages::parse,
    );
}

/// Code far deeper than the nesting limit, in every shape the fuzz tests nest: the
/// retired recogniser had no limit and overflowed the compiler's stack on 20 000 `(`;
/// the tree parser refuses it.
#[test]
fn code_far_past_the_nesting_limit() {
    for (open, fill, close) in [
        ("(", "1", ")"),
        ("[", "1", "]"),
        ("-", "1", ""),
        ("if true { ", "x", " }"),
        ("{ ", "", " }"),
        ("x => ", "x", ""),
        ("f(", "", ")"),
        ("match x { _ => ", "1", " }"),
    ] {
        let k = 20_000;
        let text = format!("{}{fill}{}", open.repeat(k), close.repeat(k));
        on_stack(
            patina_syntax::COMPILER_STACK,
            text,
            patina_fuzz::stages::parse,
        );
    }
    let parens = format!("{}1{}", "(".repeat(20_000), ")".repeat(20_000));
    on_stack(patina_syntax::COMPILER_STACK, parens, |text| {
        let parse = patina_syntax::parse_expr(text);
        match parse.errors.first() {
            Some(e) if e.message.contains("levels deep") => Ok(()),
            Some(e) => Err(format!("the parser: {}", e.message)),
            None => Err("the parser takes 20 000 `(`".into()),
        }
    });
}

/// A program that runs long (a generated one, nested loops and all): `wasmi`'s default
/// tail-call dispatch, in a debug build, took stack for every instruction run and
/// overflowed it. The harness's bug, fixed with `portable-dispatch`; the compiler's
/// wasm was right.
#[test]
fn a_long_run_as_wasm() {
    runs_to(
        include_str!("regressions/a-long-run-as-wasm.pta"),
        &[
            ("oi0", 0),
            ("oi1", (-i64::MAX) as u64),
            ("oi2", 0),
            ("of0", 0),
            ("of1", 0),
            ("ob0", 0),
            ("ot0", (-0.0f64).to_bits()),
            ("od0", 0),
        ],
    );
}

/// `max(x, NaN)` was NaN while `max(NaN, x)` was `x`: the comparison picked the second
/// whenever it failed. A NaN never wins now (IEEE maxNum, minNum), in either order, on
/// every path; two NaNs give NaN [the owner's decision, 2026-12-05].
#[test]
fn a_nan_never_wins_max_or_min() {
    runs_to(
        "actor L {
    var of0 = 0.0
    var of1 = 0.0
    var of2 = 0.0
    var of3 = 0.0
    var of4 = 0.0
    var of5 = 0.0
    var ob0 = false

    pub fn go() {
        let zero = 0.0
        let nan = zero / zero
        let x = 2.5
        of0 = max(nan, x)
        of1 = max(x, nan)
        of2 = min(nan, x)
        of3 = min(x, nan)
        of4 = max(x, nan, -1.0)
        of5 = min(-1.0, nan, x)
        let both = max(nan, nan)
        ob0 = both != both
    }
}
",
        &[
            ("of0", 2.5f64.to_bits()),
            ("of1", 2.5f64.to_bits()),
            ("of2", 2.5f64.to_bits()),
            ("of3", 2.5f64.to_bits()),
            ("of4", 2.5f64.to_bits()),
            ("of5", (-1.0f64).to_bits()),
            ("ob0", 1),
        ],
    );
}

/// `s[i]` is the one-character string at character `i` from 0, `none` outside the
/// string: the same on every path [the owner's decision, 2026-12-05].
#[test]
fn a_string_is_indexed_by_character_on_every_path() {
    runs_to(
        "actor L {
    var ob0 = false
    var ob1 = false
    var ob2 = false
    var ob3 = false
    var ob4 = false
    var oi0 = 0

    pub fn go() {
        let s = \"Zo\u{eb}\u{1d11e}!\"
        ob0 = (s[0] ?? \"-\") == \"Z\"
        ob1 = (s[2] ?? \"-\") == \"\u{eb}\"
        ob2 = (s[3] ?? \"-\") == \"\u{1d11e}\"
        ob3 = (s[5] ?? \"-\") == \"-\" && (s[-1] ?? \"-\") == \"-\"
        ob4 = (s[4] ?? \"-\") == \"!\"
        oi0 = (s[3] ?? \"\").length
    }
}
",
        &[
            ("ob0", 1),
            ("ob1", 1),
            ("ob2", 1),
            ("ob3", 1),
            ("ob4", 1),
            ("oi0", 1),
        ],
    );
}

/// The formatter glued an asset and a member's dot after it into one longer asset
/// (`@e:b .t` to `@e:b.t`), and its meaning check refused the file (found porting a
/// real mod; the fuzzer's minimised case).
#[test]
fn a_member_of_an_asset_formats() {
    for text in patina_fuzz::corpus::seeds().filter(|e| e.name.starts_with("seed:asset-member")) {
        patina_fuzz::stages::format(&text.text).unwrap();
    }
}
