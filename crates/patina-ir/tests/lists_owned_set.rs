//! `xs[i] = v` on a `var` local writes the row where it is once the local alone
//! holds its rows (`patina_ir::lower`, the local's ownership), run by the
//! interpreter and by the toy's wasm runner alike. A list the local got from
//! anywhere it may share rows with is copied by its first write, and every other
//! holder keeps the items it had.
//!
//! What fails without the rule: each aliasing case writes a place a second holder
//! can read. Writing in place whenever the local's first value came in (a local
//! that owns the rows it is given) fails the cases from a unit var, a setting, a
//! parameter, a field, another list's item and a call's result: the source shows the
//! write. Keeping ownership through a read of the local (`let b = a`, a loop over
//! it, a branch that wrote it) fails the copy, loop and branch cases: the copy or
//! the loop sees the later write. The repeated writes fail on the old lowering,
//! which copied the list on every write.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;
use patina_toy::run::Tier;
use patina_toy::run::wasm::Wasm;

const SRC: &str = "struct Bag {
    items: [int]
}

actor L {
    var roster: [int] = [1, 2]
    let preset = [5, 6]
    var waited = 0
    var kept: [int] = []
    var passed = 0

    fn mix(s: int, xs: [int]) -> int {
        var h = (s * 31 + xs.count) % 1000000007
        for x in xs {
            h = (h * 31 + x) % 1000000007
        }
        return h
    }

    fn two() -> [int] {
        var r: [int] = []
        r.add(1)
        r.add(2)
        return r
    }

    fn same(xs: [int]) -> [int] {
        return xs
    }

    fn copy_then_write() -> int {
        var a = two()
        a[0] = 7
        let snap = a
        a[1] = 8
        return mix(mix(0, xs: snap), xs: a)
    }

    fn copy_then_both_write() -> int {
        var a = two()
        a[0] = 7
        var b = a
        b[1] = 8
        a[1] = 9
        return mix(mix(0, xs: a), xs: b)
    }

    fn adds_in_place() -> int {
        var a = two()
        a[0] += 5
        let snap = a
        a[0] += 5
        return mix(mix(0, xs: snap), xs: a)
    }

    fn owned_then_returned() -> int {
        var a = two()
        a[0] = 7
        let b = same(a)
        a[1] = 8
        return mix(mix(0, xs: b), xs: a)
    }

    fn owned_then_field() -> int {
        var a = two()
        a[0] = 7
        let bag = Bag(items: a)
        a[1] = 8
        return mix(mix(0, xs: bag.items), xs: a)
    }

    fn owned_then_item() -> int {
        var a = two()
        a[0] = 7
        let outer = [a, [3]]
        a[1] = 8
        var h = mix(0, xs: a)
        if let first = outer[0] {
            h = mix(h, xs: first)
        }
        return h
    }

    fn owned_then_var() -> int {
        var a = two()
        a[0] = 7
        roster = a
        a[1] = 8
        return mix(mix(0, xs: roster), xs: a)
    }

    fn from_var() -> int {
        var a = roster
        a[0] = 9
        return mix(mix(0, xs: roster), xs: a)
    }

    fn from_setting() -> int {
        var a = preset
        a[0] = 9
        return mix(mix(0, xs: preset), xs: a)
    }

    fn param_of(xs: [int]) -> int {
        var a = xs
        a[0] = 9
        return mix(mix(0, xs: xs), xs: a)
    }

    fn from_param() -> int {
        return param_of(two())
    }

    fn from_field() -> int {
        let bag = Bag(items: two())
        var a = bag.items
        a[0] = 9
        return mix(mix(0, xs: bag.items), xs: a)
    }

    fn from_item() -> int {
        let outer = [two(), [3]]
        var a: [int] = []
        if let first = outer[0] {
            a = first
        }
        a[0] = 9
        var h = mix(0, xs: a)
        if let first = outer[0] {
            h = mix(h, xs: first)
        }
        return h
    }

    fn from_return() -> int {
        let base = two()
        var a = same(base)
        a[0] = 9
        return mix(mix(0, xs: base), xs: a)
    }

    fn across() {
        var a = two()
        a[0] = 7
        wait 0.1s
        a[1] = 8
        let snap = a
        a[0] = 9
        waited = mix(mix(0, xs: a), xs: snap)
    }

    fn kick() {
        start across()
    }

    // A call that may wait keeps the list it is given and, told not to, returns
    // without suspending: the caller's next write must copy all the same.
    fn keep_then(xs: [int], pause: bool) {
        kept = xs
        if pause {
            wait 0.1s
        }
    }

    fn pass_by() {
        var a = two()
        a[0] = 7
        keep_then(a, pause: false)
        a[1] = 8
        passed = mix(mix(0, xs: kept), xs: a)
    }

    fn kick_pass() {
        start pass_by()
    }

    fn passed_code() -> int {
        return passed
    }

    fn waited_code() -> int {
        return waited
    }

    fn walked() -> int {
        var a = two()
        a[0] = 1
        for x in a {
            a[1] = x + 10
        }
        return mix(0, xs: a)
    }

    fn one_branch(hit: bool) -> int {
        var a = two()
        if hit { a[0] = 7 }
        let b = a
        a[1] = 9
        return mix(mix(0, xs: a), xs: b)
    }

    fn branch_taken() -> int {
        return one_branch(true)
    }

    fn branch_not_taken() -> int {
        return one_branch(false)
    }

    fn many(n: int) -> int {
        var a = two()
        var i = 0
        while i < n {
            a[i % 2] = i
            i += 1
        }
        return mix(0, xs: a)
    }

    fn outside() {
        var a = two()
        a[0] = 3
        a[5] = 1
    }
}
";

/// A hash of lists, each its count and then its items: `L.mix`.
fn mix(s: i64, xs: &[i64]) -> i64 {
    const M: i64 = 1_000_000_007;
    let mut h = (s * 31 + xs.len() as i64) % M;
    for x in xs {
        h = (h * 31 + x) % M;
    }
    h
}

fn lists(ls: &[&[i64]]) -> i64 {
    ls.iter().fold(0, |s, xs| mix(s, xs))
}

/// Each case, and the lists it gives in order.
fn cases() -> Vec<(&'static str, i64)> {
    vec![
        ("copy_then_write", lists(&[&[7, 2], &[7, 8]])),
        ("copy_then_both_write", lists(&[&[7, 9], &[7, 8]])),
        ("adds_in_place", lists(&[&[6, 2], &[11, 2]])),
        ("from_var", lists(&[&[1, 2], &[9, 2]])),
        ("from_setting", lists(&[&[5, 6], &[9, 6]])),
        ("from_param", lists(&[&[1, 2], &[9, 2]])),
        ("from_field", lists(&[&[1, 2], &[9, 2]])),
        ("from_item", lists(&[&[9, 2], &[1, 2]])),
        ("from_return", lists(&[&[1, 2], &[9, 2]])),
        // The loop walks the items it began with: its second turn reads 2.
        ("walked", lists(&[&[1, 12]])),
        ("branch_taken", lists(&[&[7, 9], &[7, 2]])),
        ("branch_not_taken", lists(&[&[1, 9], &[1, 2]])),
        // Rows the local owned, then shared: the other holder keeps them.
        ("owned_then_returned", lists(&[&[7, 2], &[7, 8]])),
        ("owned_then_field", lists(&[&[7, 2], &[7, 8]])),
        ("owned_then_item", lists(&[&[7, 8], &[7, 2]])),
        // Last: it changes the unit var `from_var` reads.
        ("owned_then_var", lists(&[&[7, 2], &[7, 8]])),
    ]
}

/// What `L.across` keeps in `waited`.
fn across_wait() -> i64 {
    lists(&[&[9, 8], &[7, 8]])
}

fn wasm_of(src: &str) -> Wasm {
    let built = patina_toy::build::build("lists", &[("scripts/lists.pta".into(), src.into())])
        .unwrap_or_else(|d| panic!("{d:?}"));
    Wasm::new(&built.linked.core, Default::default(), Default::default()).expect("instantiates")
}

#[test]
fn a_write_at_a_place_keeps_every_other_holder_s_items_on_the_interpreter() {
    let c = compile(SRC);
    for (f, want) in cases() {
        let mut w = World::new(&c);
        let got = w.call(&format!("L.{f}"), &[]).unwrap()[0].i64();
        assert_eq!(got, want, "{f}");
    }
}

#[test]
fn a_write_at_a_place_keeps_every_other_holder_s_items_on_wasm() {
    for (f, want) in cases() {
        let mut wasm = wasm_of(SRC);
        assert_eq!(wasm.run(&format!("L.{f}")).expect("runs"), want, "{f}");
    }
}

#[test]
fn a_list_written_across_a_wait_is_copied_before_its_write() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("L.kick", &[]).unwrap();
    assert_eq!(w.int("L", "waited"), 0, "it waits first");
    w.advance(40).unwrap();
    assert_eq!(w.int("L", "waited"), across_wait(), "on the interpreter");

    let mut wasm = wasm_of(SRC);
    wasm.run("L.kick").expect("starts");
    for tick in 1..=40 {
        wasm.set_now(tick);
        if (0..=tick).contains(&wasm.wake()) {
            wasm.resume(tick).expect("resumes");
        }
    }
    assert_eq!(
        wasm.run("L.waited_code").expect("reads"),
        across_wait(),
        "on wasm"
    );
}

/// A list the local owns takes no new rows for a write: 10,000 writes copy it
/// once.
#[test]
fn repeated_writes_take_no_heap_after_the_first() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    let heap = w.m.host.heap;
    let got = w.call("L.many", &[Val::I64(10_000)]).unwrap()[0].i64();
    assert_eq!(got, lists(&[&[9_998, 9_999]]));
    let used = w.m.host.heap - heap;
    // `two`'s rows (one copy of none, then a row an add) and the one copy.
    assert!(used <= 64, "{used} bytes of heap for 10,000 writes");
}

/// A place outside the list still fails the run at the line, when the list is
/// the local's own.
#[test]
fn a_write_outside_an_owned_list_fails_the_run() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    assert!(
        w.call("L.outside", &[]).is_err(),
        "writing place 5 of two items"
    );
}

/// A call that may wait, given the list and returning without suspending: the list it
/// kept keeps its items when the caller writes its own after the call.
#[test]
fn a_list_given_to_a_call_that_returns_without_waiting_is_copied_before_its_write() {
    let want = lists(&[&[7, 2], &[7, 8]]);
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("L.kick_pass", &[]).unwrap();
    w.advance(5).unwrap();
    assert_eq!(w.int("L", "passed"), want, "on the interpreter");

    let mut wasm = wasm_of(SRC);
    wasm.run("L.kick_pass").expect("starts");
    for tick in 1..=5 {
        wasm.set_now(tick);
        if (0..=tick).contains(&wasm.wake()) {
            wasm.resume(tick).expect("resumes");
        }
    }
    assert_eq!(wasm.run("L.passed_code").expect("reads"), want, "on wasm");
}
