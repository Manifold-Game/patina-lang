//! lang-core-2: data structures, compiled. Each mod is built from strings through
//! every stage against Manifold's real host bundle and its linked module run on a
//! scripted host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

// ---- stage 1: lists as values in a run (C01) --------------------------------------

const IN_A_RUN: &str = "struct Fruit {
    name: string
    stock: int
}

component Lists {
    var out = 0

    fn digits(xs: [int]) -> int {
        var s = 0
        for x in xs { s = s * 10 + x }
        return s
    }

    on use(other) {
        var xs = [4, 1, 3]
        let copy = xs
        xs[0] = 2
        xs[1] += 5
        xs.insert(9, at: 1)
        let gone = xs.remove(at: 3) ?? 0
        let fruit = [Fruit(name: \"pear\", stock: 1), Fruit(name: \"fig\", stock: 2), Fruit(name: \"apple\", stock: 3)]
        // xs = [2, 9, 6]; copy = [4, 1, 3]; by name: apple 3, fig 2, pear 1.
        out = digits(xs) * 1000000 + digits(copy) * 1000 + digits(fruit.sort_by(f => f.name).map(f => f.stock))
        out += (xs[5] ?? 7) * 10000000000 + gone * 100000000000
    }
}
";

#[test]
fn lists_in_a_run_compiled() {
    let Some(_) = backend() else { return };
    let want = 296 * 1_000_000 + 413 * 1000 + 321 + 7 * 10_000_000_000 + 3 * 100_000_000_000;
    assert_eq!(used(IN_A_RUN, "Lists", "lists", seen(0)), seen(want));
}
