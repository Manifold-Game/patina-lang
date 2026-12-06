//! Proof of a decided rule of time of day (decision-proofs, unit r4/proofs-b): a
//! world with no day reads `12:00`. Built from a string against Manifold's real host
//! bundle and run on a scripted host whose world has no sun; fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const SHOWN: &str = "component Shown {
    var said = \"\"

    on use(other) {
        said = \"{world.clock.now}\"
    }
}
";

/// The engine's `sun-of` gives none for a world with no day: `world.clock.now` is
/// noon.
#[test]
fn a_world_with_no_day_reads_noon() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("shown.pta", SHOWN)]));
    let mut h = Scripted::new();
    h.on("manifold:world/world-time#sun-of", |cx, args| {
        let patina_interp::Val::I32(rp) = args[2] else {
            panic!("sun-of's return area: {args:?}")
        };
        cx.mem.write(rp as u32, &[0u8; 16]).unwrap();
        Ok(vec![])
    });
    h.parts
        .insert((4, part("shown")), Bytes::default().text("").done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Shown", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("shown"))],
        Bytes::default().text("12:00").done()
    );
    assert_eq!(
        run.host().asked("manifold:world/world-time#sun-of").len(),
        1
    );
}
