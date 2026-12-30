//! A list a `var` local builds with `add` grows in place where its rows end the
//! heap (`patina_ir::lists::PUSH`), run by the interpreter and by the toy's wasm
//! runner alike, and every other holder of the rows keeps the items it had: a list
//! the local got from another local, a unit var, a setting, a parameter, a struct's
//! field, another list's item, a call's result or across a wait. Building a list one
//! `add` after another, with nothing else allocated between them, costs memory and
//! steps in proportion to its count; an allocation between two adds (a second list
//! growing in the same loop, a string built for the item) copies the rows, which
//! these cases don't measure.
//!
//! What fails without the change: the size cases fail on the interpreter while its
//! heap global doesn't follow the host's allocations (`patina_interp`), as then no
//! list's rows ever end the heap and every `add` copies the list: its heap grows with
//! the square of the count. The aliasing cases are written so that each local that
//! shares rows grows too: growing in place whenever an `add` is reached (the push's
//! check that the rows end the heap forced true) writes the second holder's item over
//! the first's row, and each of those cases fails.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;
use patina_toy::run::Tier;
use patina_toy::run::wasm::Wasm;

/// [`mix`] as Patina, with the cases.
const SRC: &str = "struct Bag {
    items: [int]
}

actor L {
    var roster: [int] = [1, 2]
    let preset = [5, 6]
    var waited = 0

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

    fn copy_then_first_grows() -> int {
        var a = two()
        a.add(3)
        let snap = a
        var b = a
        a.add(4)
        b.add(5)
        return mix(mix(mix(0, xs: snap), xs: a), xs: b)
    }

    fn copy_then_second_grows() -> int {
        var a = two()
        a.add(3)
        var b = a
        b.add(4)
        a.add(5)
        return mix(mix(0, xs: a), xs: b)
    }

    fn from_var() -> int {
        var a = roster
        a.add(3)
        roster.add(4)
        return mix(mix(0, xs: roster), xs: a)
    }

    fn from_setting() -> int {
        var a = preset
        a.add(7)
        var b = preset
        b.add(8)
        return mix(mix(mix(0, xs: preset), xs: a), xs: b)
    }

    fn param_of(xs: [int]) -> int {
        var a = xs
        a.add(3)
        var b = xs
        b.add(4)
        return mix(mix(mix(0, xs: xs), xs: a), xs: b)
    }

    fn from_param() -> int {
        var xs = two()
        xs.add(9)
        return param_of(xs)
    }

    fn from_field() -> int {
        let bag = Bag(items: two())
        var a = bag.items
        a.add(3)
        var b = bag.items
        b.add(4)
        return mix(mix(mix(0, xs: bag.items), xs: a), xs: b)
    }

    fn from_item() -> int {
        let outer = [two(), [3]]
        var a: [int] = []
        var b: [int] = []
        if let first = outer[0] {
            a = first
            b = first
        }
        a.add(5)
        b.add(6)
        var h = mix(mix(0, xs: a), xs: b)
        if let first = outer[0] {
            h = mix(h, xs: first)
        }
        return h
    }

    fn from_return() -> int {
        let base = two()
        var a = same(base)
        a.add(3)
        var b = same(base)
        b.add(4)
        return mix(mix(mix(0, xs: base), xs: a), xs: b)
    }

    fn across() {
        var a = two()
        a.add(3)
        let snap = a
        wait 0.1s
        a.add(4)
        var b = snap
        b.add(5)
        waited = mix(mix(mix(0, xs: a), xs: snap), xs: b)
    }

    fn kick() {
        start across()
    }

    fn waited_code() -> int {
        return waited
    }

    fn walked() -> int {
        var a = two()
        for x in a {
            a.add(x + 10)
        }
        return mix(0, xs: a)
    }

    fn one_branch(grow: bool) -> int {
        var a: [int] = []
        a.add(1)
        if grow { a.add(2) }
        let b = a
        a.add(3)
        var c = b
        c.add(4)
        return mix(mix(mix(0, xs: a), xs: b), xs: c)
    }

    fn branch_taken() -> int {
        return one_branch(true)
    }

    fn branch_not_taken() -> int {
        return one_branch(false)
    }
}
";

/// A hash of lists, each its count and then its items.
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
        // `let snap = a` and `var b = a`, then `a` grows: neither sees it.
        (
            "copy_then_first_grows",
            lists(&[&[1, 2, 3], &[1, 2, 3, 4], &[1, 2, 3, 5]]),
        ),
        // `var b = a`, then `b` grows: `a` doesn't see it.
        (
            "copy_then_second_grows",
            lists(&[&[1, 2, 3, 5], &[1, 2, 3, 4]]),
        ),
        ("from_var", lists(&[&[1, 2, 4], &[1, 2, 3]])),
        ("from_setting", lists(&[&[5, 6], &[5, 6, 7], &[5, 6, 8]])),
        (
            "from_param",
            lists(&[&[1, 2, 9], &[1, 2, 9, 3], &[1, 2, 9, 4]]),
        ),
        ("from_field", lists(&[&[1, 2], &[1, 2, 3], &[1, 2, 4]])),
        ("from_item", lists(&[&[1, 2, 5], &[1, 2, 6], &[1, 2]])),
        ("from_return", lists(&[&[1, 2], &[1, 2, 3], &[1, 2, 4]])),
        // The loop walks the two items it began with, as it did before.
        ("walked", lists(&[&[1, 2, 11, 12]])),
        ("branch_taken", lists(&[&[1, 2, 3], &[1, 2], &[1, 2, 4]])),
        ("branch_not_taken", lists(&[&[1, 3], &[1], &[1, 4]])),
    ]
}

/// What `L.across` keeps in `waited`.
fn across_wait() -> i64 {
    lists(&[&[1, 2, 3, 4], &[1, 2, 3], &[1, 2, 3, 5]])
}

fn wasm_of(src: &str) -> Wasm {
    let built = patina_toy::build::build("lists", &[("scripts/lists.pta".into(), src.into())])
        .unwrap_or_else(|d| panic!("{d:?}"));
    Wasm::new(&built.linked.core, Default::default(), Default::default()).expect("instantiates")
}

fn interp_call(w: &mut World<'_>, name: &str, args: &[Val]) -> i64 {
    w.call(name, args).unwrap()[0].i64()
}

/// The heap and the steps `Big.build(n)` takes.
fn cost(w: &mut World<'_>, n: i64) -> (u64, u64) {
    let (heap, fuel) = (w.m.host.heap, w.m.fuel);
    assert_eq!(interp_call(w, "Big.build", &[Val::I64(n)]), n);
    (u64::from(w.m.host.heap - heap), fuel - w.m.fuel)
}

#[test]
fn a_holder_of_shared_rows_keeps_its_items_on_the_interpreter() {
    let c = compile(SRC);
    for (f, want) in cases() {
        let mut w = World::new(&c);
        assert_eq!(interp_call(&mut w, &format!("L.{f}"), &[]), want, "{f}");
    }
}

#[test]
fn a_holder_of_shared_rows_keeps_its_items_on_wasm() {
    for (f, want) in cases() {
        let mut wasm = wasm_of(SRC);
        assert_eq!(wasm.run(&format!("L.{f}")).expect("runs"), want, "{f}");
    }
}

#[test]
fn a_list_kept_across_a_wait_is_copied_before_it_grows() {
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

const SIZES: &str = "actor Big {
    fn build(n: int) -> int {
        var xs: [int] = []
        var i = 0
        while i < n {
            xs.add(i)
            i += 1
        }
        return xs.count
    }

    fn small() -> int {
        return build(9216)
    }

    fn large() -> int {
        return build(100000)
    }
}
";

const SMALL: i64 = 9_216;
const LARGE: i64 = 100_000;

/// `large / small` within twice the ratio of the counts: a cost that grows with the
/// count's square is about eleven times over it.
fn linear(what: &str, small: u64, large: u64) {
    assert!(small > 0, "{what}: the small list cost nothing");
    assert!(
        large * (SMALL as u64) < 2 * (LARGE as u64) * small,
        "{what}: {small} for {SMALL} adds and {large} for {LARGE} is more than linear"
    );
}

#[test]
fn building_a_list_is_linear_in_heap_and_steps_on_the_interpreter() {
    let c = compile(SIZES);
    let mut w = World::new(&c);
    w.m.fuel = 1 << 40;
    let (heap_small, steps_small) = cost(&mut w, SMALL);
    // A row a list's add, and one copy: the square would be hundreds of megabytes.
    assert!(
        heap_small <= 4 * 8 * SMALL as u64,
        "{heap_small} bytes of heap for {SMALL} adds"
    );
    let (heap_large, steps_large) = cost(&mut w, LARGE);
    assert!(
        heap_large <= 4 * 8 * LARGE as u64,
        "{heap_large} bytes of heap for {LARGE} adds"
    );
    linear("heap", heap_small, heap_large);
    linear("steps", steps_small, steps_large);
}

#[test]
fn building_a_list_stays_within_memory_on_wasm() {
    let mut wasm = wasm_of(SIZES);
    let base = wasm.memory_bytes();
    assert_eq!(wasm.run("Big.small").expect("runs"), SMALL);
    let small = wasm.memory_bytes() - base;
    assert!(
        small <= 1 << 20,
        "{small} bytes more memory for {SMALL} adds"
    );
    assert_eq!(wasm.run("Big.large").expect("runs"), LARGE);
    let large = wasm.memory_bytes() - base;
    assert!(
        large <= 4 << 20,
        "{large} bytes more memory for {LARGE} adds"
    );
}
