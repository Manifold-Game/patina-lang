//! lang-core-1: the five decided core features, compiled. Each mod is built from
//! strings through every stage against Manifold's real host bundle and its linked
//! module run on a scripted host (`patina_interp::scripted`). Fails without an
//! engine.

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

// ---- 1. `match` in full (C18) -----------------------------------------------------

const MATCHES: &str = "enum Speed { slow, fast }
enum Inner { inner(x: int, y: int), empty }
enum Move {
    go(speed: Speed, steps: int)
    wrap(inside: Inner, tag: string)
    stop
}

component Matches {
    var out = 0

    fn make(n: int) -> Move {
        if n == 0 { return .go(.fast, steps: 3) }
        if n == 1 { return .wrap(.inner(4, y: 5), tag: \"a\") }
        return .stop
    }

    fn walk(n: int) -> int => match make(n) {
        .go(.fast, 3) => 1
        .go(_, steps) where steps > 5 => 2
        .go(_, _) => 3
        .wrap(.inner(x, 5), \"a\") => 10 + x
        .wrap(_, _) => 4
        .stop => 5
    }

    fn word(n: int) -> int => match n {
        0 => 100
        -1 => 200
        big where big > 9 => big
        else => 0
    }

    fn flag(b: bool) -> int => match b {
        true => 1000
        false => 2000
    }

    on use(other) {
        out = walk(0) + walk(1) + walk(2) + word(0) + word(-1) + word(40) + word(3) + flag(out == 0)
    }
}
";

#[test]
fn a_match_in_full_runs_compiled() {
    let Some(_) = backend() else { return };
    // 1 + 14 + 5 + 100 + 200 + 40 + 0 + 1000
    assert_eq!(used(MATCHES, "Matches", "matches", seen(0)), seen(1360));
}
