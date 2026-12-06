//! Proofs of decided rules of conserved amounts (decision-proofs, unit r4/proofs-b),
//! compiled and run on a scripted host: none of an amount asks the engine nothing
//! and merging into it fails the run, and a split of a var fails at the call with
//! `.busy` when the engine says another run holds the amount. Each mod is built
//! from strings against Manifold's real host bundle; fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const AMOUNTS: &str = "manifold:item/amounts#";

/// The calls the run made to the engine's amounts.
fn amount_calls(h: &Scripted) -> Vec<String> {
    h.log
        .iter()
        .filter(|a| a.name.starts_with(AMOUNTS))
        .map(|a| a.name.clone())
        .collect()
}

const ZERO: &str = "pub amount Coins

component Till {
    var balance: Coins = Coins.zero
    var n = 0

    on use(other) {
        let z = Coins.mint(0, reason: \"nothing\")
        let part = z.split(0)
        part.burn(reason: \"none\")
        balance.merge(z)
        match balance.split(0) {
            c: Coins => {
                n += 10
                c.burn(reason: \"none\")
            }
            .not_enough => { n += 100 }
            .busy => { n += 1000 }
        }
        n += 1
    }
}
";

/// None of an amount is a value of its own: a mint, a take or a split of 0 gives it
/// at once, and a put, a burn or a merge of it does nothing; none of them asks the
/// engine, so a fee of 0 can't fail the run.
#[test]
fn none_of_an_amount_asks_the_engine_nothing() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("till.pta", ZERO)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("till")), default_of(&decls, "till"));
    let mut run = Run::new(&linked, h);
    run.dispatch("Till", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(amount_calls(run.host()), Vec::<String>::new());
    let after = run.host().parts[&(4, part("till"))].clone();
    assert_eq!(after.last().copied(), Some(22), "n is 11: {after:?}");
}

const INTO_NONE: &str = "pub amount Coins

component Till {
    var n = 0

    on use(other) {
        let z = Coins.mint(0, reason: \"nothing\")
        z.merge(Coins.mint(3, reason: \"some\"))
        z.burn(reason: \"none\")
        n = 1
    }
}
";

/// Merging into none of an amount fails the run: the value merged in would have
/// nowhere to go.
#[test]
fn merging_into_none_of_an_amount_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("till.pta", INTO_NONE)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("till")), default_of(&decls, "till"));
    // `mint`: held value 7.
    h.on("manifold:item/amounts#mint", |cx, args| {
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 7);
        cx.u32(rp + 8, 7);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let got = run.dispatch("Till", "use", (4, 40), (5, 50));
    assert!(
        matches!(got, Err(patina_interp::Trap::Unreachable { line: 8 })),
        "the run fails at the merge: {got:?}"
    );
    let why = run.host().failing.last().expect("a reason is given");
    assert!(
        why.contains("it holds none to merge into"),
        "the run fails in words: {why}"
    );
    assert_eq!(
        run.host().parts[&(4, part("till"))],
        default_of(&decls, "till"),
        "nothing of it is kept"
    );
}

const PURSE: &str = "pub amount Coins

component Purse {
    var balance: Coins = Coins.zero
    var said = 0

    on use(other) {
        match balance.split(5) {
            c: Coins => {
                said = 1
                balance.merge(c)
            }
            .not_enough => { said = 2 }
            .busy => { said = 3 }
        }
    }
}
";

/// A split of a var fails at the call, with `.not_enough`, or `.busy` when the
/// engine says another run this tick holds that amount (the engine's `busy`).
#[test]
fn a_split_of_a_var_fails_at_the_call_with_busy() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("purse.pta", PURSE)]));
    let decls = declared(&backend, &linked);
    // The engine's `amount-error` cases: not-enough 0, busy 3.
    for (case, want) in [(0u8, 4u8), (3, 6)] {
        let mut h = Scripted::new();
        h.server = true;
        h.parts
            .insert((4, part("purse")), default_of(&decls, "purse"));
        h.on("manifold:item/amounts#take", move |cx, args| {
            let rp = args.last().unwrap().i32() as u32;
            cx.u8(rp, 1);
            cx.u8(rp + 8, case);
            cx.u64(rp + 16, 0);
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        run.dispatch("Purse", "use", (4, 40), (5, 50)).unwrap();
        assert_eq!(
            run.host().asked("manifold:item/amounts#take").len(),
            1,
            "taken at the call"
        );
        let after = run.host().parts[&(4, part("purse"))].clone();
        assert_eq!(after.last().copied(), Some(want), "case {case}: {after:?}");
    }
}
