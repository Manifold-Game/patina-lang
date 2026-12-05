//! `random` in predicted code (P7): a draw is the run's, seeded from the call's seed
//! (the world's prediction salt, the player, the input tick and the handler, which
//! the engine hands each predicted run), so the presser's machine and the server draw
//! the same. The linked module's predicted entry is called as the engine calls it, on
//! each machine, against a scripted host that writes down every import. Fails
//! without an engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const PRESSER: u64 = 7;
const LASTING: u64 = 777;

/// Every kind of draw in predicted code: whole numbers of a range written in the
/// call, a float range, a helper's draw, and a draw after a `server { }` block that
/// draws too.
const DICE: &str = "component Dice {
    sync var a = 0
    sync var b = 0
    sync var c = 0
    sync var d = 0
    sync var spread = 0.0
    var kept = 0

    predicted on press(@game:cast) {
        a = random(in: 1..6)
        b = random(in: 1..6)
        c = roll()
        spread = random(in: 0.9..1.1)
        server { kept = random(in: 1..1000) }
        d = random(in: 1..1000000)
    }

    fn roll() -> int {
        return random(in: 1..100)
    }
}
";

/// A host for body [`PRESSER`] carrying `Dice`, on the server or the presser's
/// machine. The world's draw (`world-time.random`) answers only on the server.
fn host(server: bool) -> Scripted {
    let mut h = Scripted::new();
    h.server = server;
    h.presser = Some(PRESSER);
    h.parts.insert(
        (PRESSER, part("dice--public")),
        Bytes::default()
            .int(0)
            .int(0)
            .int(0)
            .int(0)
            .float(0.0)
            .done(),
    );
    if server {
        h.parts
            .insert((PRESSER, part("dice")), Bytes::default().int(0).done());
        h.on("manifold:world/world-time#random", |_, _| {
            Ok(vec![Val::I64(41)])
        });
        h.on("manifold:entity/entity#ref-of", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, args[0].i64() as u64);
            cx.u64(rp + 24, LASTING);
            Ok(vec![])
        });
    }
    h
}

/// The synced part a press with `seed` leaves on the machine, and that machine's
/// host after the run.
fn press(linked: &patina_manifold::Linked, server: bool, seed: u64) -> (Vec<u8>, Scripted) {
    let mut run = Run::new(linked, host(server));
    run.predicted_seeded("Dice.press@game:cast", PRESSER, Trigger::Press, seed)
        .unwrap_or_else(|e| panic!("the run (server: {server}): {e:?}"));
    let public = run.host().parts[&(PRESSER, part("dice--public"))].clone();
    let h = std::mem::take(run.host());
    (public, h)
}

/// The ints of the synced part: `a`, `b`, `c` and `d`.
fn ints(bytes: &[u8]) -> Vec<i64> {
    let mut at = 0;
    (0..4)
        .map(|_| {
            let mut v = 0u64;
            let mut shift = 0;
            loop {
                let b = bytes[at];
                at += 1;
                v |= u64::from(b & 0x7f) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    break;
                }
            }
            ((v >> 1) as i64) ^ -((v & 1) as i64)
        })
        .collect()
}

/// `random` in predicted code builds (it was P0835), in the handler and in a function
/// it calls, and both machines draw the same from the call's seed: the same values in
/// the synced part, none asked of the host outside `server { }`. A draw in the block
/// is the world's, on the server alone, and leaves the run's count as it was, so the
/// draw after the block is the same on the presser's machine, which skips the block.
#[test]
fn random_in_predicted_code_draws_the_same_on_both_machines() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("dice.pta", DICE)]));
    let (theirs, server) = press(&linked, true, 0x5EED);
    let (mine, presser) = press(&linked, false, 0x5EED);
    assert_eq!(mine, theirs, "the presser draws what the server draws");
    let drawn = ints(&mine);
    assert!((1..=6).contains(&drawn[0]), "{drawn:?}");
    assert!((1..=6).contains(&drawn[1]), "{drawn:?}");
    assert!((1..=100).contains(&drawn[2]), "{drawn:?}");
    assert!((1..=1_000_000).contains(&drawn[3]), "{drawn:?}");
    let spread = f64::from_le_bytes(mine[mine.len() - 8..].try_into().unwrap());
    assert!((0.9..=1.1).contains(&spread), "{spread}");
    assert!(
        presser.asked("manifold:world/world-time#random").is_empty(),
        "the presser's machine asks no host for a draw"
    );
    let world = server.asked("manifold:world/world-time#random");
    assert_eq!(world.len(), 1, "the server block's draw is the world's");
    assert_eq!(world[0].depth, 1, "inside the block");
    assert_eq!(
        server.parts[&(PRESSER, part("dice"))],
        Bytes::default().int(42).done(),
        "the world's 41 brought into 1..1000"
    );
    // The same seed again draws the same; another seed draws otherwise.
    assert_eq!(
        press(&linked, false, 0x5EED).0,
        mine,
        "a replay draws alike"
    );
    let other = press(&linked, false, 0x5EED + 1).0;
    assert_ne!(other, mine, "another press draws afresh");
    assert_eq!(press(&linked, true, 0x5EED + 1).0, other);
}

/// Two draws at one place in one run differ by the run's count, and each run counts
/// from the start again: a loop's draws are not one value, and a second press with
/// the same seed draws the first press's values.
#[test]
fn a_predicted_runs_draws_are_counted_from_its_start() {
    let Some(backend) = backend() else { return };
    let src = "component Loop {
    sync var first = 0
    sync var last = 0

    predicted on press(@game:cast) {
        for i in 0 until 8 {
            let n = random(in: 1..1000000000)
            if i == 0 { first = n }
            last = n
        }
    }
}
";
    let linked = linked(build(&backend, &[("loop.pta", src)]));
    let host = || {
        let mut h = Scripted::new();
        h.server = false;
        h.presser = Some(PRESSER);
        h.parts.insert(
            (PRESSER, part("loop--public")),
            Bytes::default().int(0).int(0).done(),
        );
        h
    };
    let mut run = Run::new(&linked, host());
    run.predicted_seeded("Loop.press@game:cast", PRESSER, Trigger::Press, 3)
        .unwrap();
    let once = run.host().parts[&(PRESSER, part("loop--public"))].clone();
    run.predicted_seeded("Loop.press@game:cast", PRESSER, Trigger::Press, 3)
        .unwrap();
    let again = run.host().parts[&(PRESSER, part("loop--public"))].clone();
    assert_eq!(once, again, "each run counts its draws from 0");
    let mut at = 0;
    let mut int = || {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = once[at];
            at += 1;
            v |= u64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
        }
        ((v >> 1) as i64) ^ -((v & 1) as i64)
    };
    let (first, last) = (int(), int());
    assert_ne!(first, last, "eight draws at one place are not one value");
}
