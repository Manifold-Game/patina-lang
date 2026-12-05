//! Decided rules of client code (decision-proofs, unit r6/proofs-1), built through
//! every stage against Manifold's real host bundle and run on a scripted host
//! (`patina_interp::scripted`). Fails without an engine.
//!
//! - client code asks what a player may do for its own player alone, and faults when
//!   asked about another player rather than answer for the wrong one [TIER-2 A2];
//! - an analytics event the engine refuses is dropped, and the run goes on [TIER-2
//!   A4].

mod review_backend_support;

use std::sync::Arc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const READ: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource";

/// `manifold:local_player`: the body 4, the lasting id sixteen 7s, the connection 9.
fn local_player() -> Vec<u8> {
    let mut b = Vec::new();
    varint(4, &mut b);
    b.extend([7u8; 16]);
    varint(9, &mut b);
    b
}

/// The lasting id's halves as `me` reads them.
const HALF: i64 = 0x0707_0707_0707_0707;

/// Where the test puts bytes it hands the guest.
const INPUT: u32 = 3 << 20;

const MANIFEST: &str = "[package]\nid = \"game\"\n\n[[permissions.declare]]\nname = \"game.open\"\ndefault = \"player\"\n";

const SIGHT: &str = "client component Sight {
    var open = 0

    on frame {
        if me.may(\"game.open\") { open = 1 }
    }
}
";

/// `patina.client.player.may` of the player whose lasting id is `(hi, lo)`: what it
/// answers, how many times the engine's `own-has` was asked, and which of the
/// module's globals the call changed.
fn may_of(hi: i64, lo: i64) -> (Vec<Val>, usize, Vec<usize>) {
    let backend = backend().expect("an engine");
    let mut db = patina_db::Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_uses(patina_manifold::package::uses_of_mod_toml(MANIFEST));
    db.set_manifest(Some(MANIFEST.to_string()));
    db.set_file("scripts/sight.pta", SIGHT.to_string());
    let linked = linked(db.build(MOD, &Default::default()));
    let me_id = backend.bundle.description.resources["local_player"].type_id;
    let mut h = Scripted::new();
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        assert_eq!(args[1].i64() as u64, me_id, "only the local player is read");
        cx.list_at(rp, 1, 4, &local_player());
        Ok(vec![])
    });
    h.on("manifold:perms/permissions#own-has", |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        for k in 1..8 {
            cx.u8(rp + k, 1);
        }
        Ok(vec![])
    });
    h.on("manifold:core/diagnostics#report", |_, _| Ok(vec![]));
    let mut run = Run::new(&linked, h);
    run.m.mem.ensure(INPUT + 64);
    run.m.mem.write(INPUT, &[1, 1]).unwrap();
    run.call(
        "patina.export.start",
        &[Val::I32(INPUT as i32), Val::I32(2)],
    )
    .unwrap();
    let node = b"game.open";
    run.m.mem.write(INPUT + 16, node).unwrap();
    let before = run.m.globals.clone();
    let out = run
        .call(
            "patina.client.player.may",
            &[
                Val::I64(4),
                Val::I64(hi),
                Val::I64(lo),
                Val::I64(9),
                Val::I64(0),
                Val::I32((INPUT + 16) as i32),
                Val::I32(node.len() as i32),
            ],
        )
        .unwrap();
    let changed = before
        .iter()
        .zip(&run.m.globals)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| i)
        .collect();
    let asked = run.host().asked("manifold:perms/permissions#own-has").len();
    (out, asked, changed)
}

/// Client code's `player.may` answers for `me` alone, from the set the server last
/// sent (`own-has`); asked of another player it asks nothing and faults (the run's
/// fault flag set), rather than answer for the wrong one.
#[test]
fn client_code_faults_when_asked_about_another_player() {
    let (out, asked, changed) = may_of(HALF, HALF);
    assert_eq!(asked, 1, "its own player: the engine's own set is asked");
    assert_eq!(out[0].i32(), 1, "and answers");
    assert!(changed.is_empty(), "no fault: {changed:?}");

    let (out, asked, changed) = may_of(1, 2);
    assert_eq!(asked, 0, "another player: nothing is asked");
    assert_eq!(out[0].i32(), 0);
    assert_eq!(changed.len(), 1, "the run's fault is set: {changed:?}");
}

const WAVES: &str = "component Waves {
    var wave = 3
    var after = 0

    on use(other) {
        analytics.emit(\"wave.end\", wave: wave, won: true)
        after = 1
    }
}
";

/// An analytics event is best effort: the engine refusing it drops it, and the run
/// goes on and keeps what it did after the emit.
#[test]
fn a_refused_analytics_event_is_dropped_and_the_run_goes_on() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("waves.pta", WAVES)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("waves")), Bytes::default().int(3).int(0).done());
    h.on("manifold:core/analytics#emit", |cx, args| {
        // A refusal, its case the first, its words empty.
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 1);
        for k in 1..16 {
            cx.u8(rp + k, 0);
        }
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Waves", "use", (4, 40), (5, 50))
        .expect("the run goes on past the refusal");
    assert_eq!(run.host().asked("manifold:core/analytics#emit").len(), 1);
    assert_eq!(
        run.host().parts[&(4, part("waves"))],
        Bytes::default().int(3).int(1).done(),
        "what the run did after the emit stands"
    );
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
}
