//! `return` inside `server { }` (review finding P9, defer half): the block's own
//! defers run, the server block ends, and only then the defers outside it, so what
//! an outer `defer` does is done as predicted code does it, not as the server's own.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "component Staff {
    var plain = 0
    sync var casts = 0

    predicted on press(@test:act) {
        defer { entity.play_sound(@test:thud) }
        casts += 1
        server {
            defer { entity.despawn() }
            if plain > 3 { return }
            plain += 1
        }
        casts += 10
    }
}
";

/// What the handler asked of the outside, in order, without the run markers.
fn asked(plain: i64, server: bool) -> (Vec<String>, i64) {
    let c = compile(SRC);
    let name = c
        .bodies
        .iter()
        .map(|b| b.qualified.clone())
        .find(|q| q.starts_with("Staff."))
        .expect("the handler");
    let params: Vec<Val> = c.body(&name).lowered.function.params[3..]
        .iter()
        .map(|t| Val::zero(*t))
        .collect();
    let mut w = World::new(&c);
    w.m.host.server = server;
    w.set_var("Staff", "plain", &[Val::I64(plain)]);
    w.call(&name, &params).unwrap();
    let log =
        w.m.host
            .log
            .iter()
            .map(|e| e.name.rsplit('.').next().unwrap_or_default().to_string())
            .collect();
    (log, w.int("Staff", "casts"))
}

#[test]
fn a_return_inside_a_server_block_ends_the_block_before_the_outer_defers() {
    // The early return, on the server.
    let (log, casts) = asked(9, true);
    assert_eq!(
        log,
        ["server_begin", "despawn", "server_end", "play_sound"],
        "the block's defer, the block's end, then the outer defer"
    );
    assert_eq!(casts, 1);
    // No return: the block ends where it ends.
    let (log, casts) = asked(0, true);
    assert_eq!(log, ["server_begin", "despawn", "server_end", "play_sound"]);
    assert_eq!(casts, 11);
    // The presser's machine skips the block.
    let (log, casts) = asked(9, false);
    assert_eq!(log, ["server_begin", "play_sound"]);
    assert_eq!(casts, 11);
}
