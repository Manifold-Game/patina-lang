//! lang-core-4: data types 2, compiled. Each mod is built from strings through every
//! stage against Manifold's real host bundle, and its linked module run on a scripted
//! host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

// ---- I1: maps keyed by entities -------------------------------------------------------

const MARKS: &str = "component Watch {
    var marks: [Entity: int] = [:]
    var seen = 0

    on use(by) {
        seen = marks.count
    }
}
";

/// An entity key whose entity is gone drops out of a map kept in a var as the run
/// reads it (dec:774-775); the rest are found again by their lasting ids, and the map
/// written back holds them alone. A map is written back from its first changed row
/// (dec:796-797): the row before the one dropped keeps its bytes, its stored handle a
/// hint the lasting id corrects; the row after it is written anew.
#[test]
fn a_gone_entity_key_drops_out_of_a_kept_map() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", MARKS)]));
    let mut h = Scripted::new();
    h.server = true;
    // Three keys: lasting ids 1001, 1002 (gone) and 1003, by stale handles.
    let mut start = Bytes::default().uint(3);
    for (handle, id, value) in [(11u64, 1001u64, 5i64), (12, 1002, 6), (13, 1003, 7)] {
        start = start.uint(handle).uint(id).int(value);
    }
    h.parts.insert((4, part("watch")), start.int(0).done());
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let found = match args[0].i64() {
            1001 => Some(111u64),
            1003 => Some(113),
            _ => None,
        };
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(found.is_some()));
        cx.u64(rp + 16, found.unwrap_or(0));
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![patina_interp::Val::I64(100)])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Watch", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("watch"))].clone();
    let want = Bytes::default()
        .uint(2)
        .uint(11)
        .uint(1001)
        .int(5)
        .uint(113)
        .uint(1003)
        .int(7)
        .int(2)
        .done();
    assert_eq!(after, want, "two found again, the gone one left out");
}
