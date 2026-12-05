//! The host's size and rate caps on raised messages are per mod per tick (decision-
//! proofs, unit r8/harness): 4,096 records and 1 MiB of arguments. Two mods' shouters
//! (`tests/mods/patina-r8-harness/scripts/shout.pta` and the same in
//! `patina-r8-harness-b`) raise in the same tick:
//!
//! - `each_mod_raises_up_to_4096_records_a_tick`: both raise 4,096 in one tick; in
//!   another, one raises 4,097 and fails at the raise while the other's 4,096 go.
//! - `each_mod_raises_up_to_1_mib_of_arguments_a_tick`: both raise 900 KB in one
//!   tick (1.8 MB between them); in another, one raises 1.2 MB and fails at the raise
//!   while the other's 900 KB go.
//!
//! The one-mod case (an event's words past 4,096 bytes, a tick's 4,097th raise and
//! raises past 1 MiB) is `proofs_e_caps.rs::an_events_words_and_a_ticks_raises_are_capped`.

mod proofs_r8_harness_rig;
mod support;

use proofs_r8_harness_rig::{Rig, int, rig_with};

const A: &str = "patina-r8-harness:shouter";
const B: &str = "patina-r8-harness-b:shouter";
const CAPPED: &str = "raised more script events than a mod may in one tick";

struct Shouters {
    r: Rig,
    a: u64,
    b: u64,
}

fn shouters() -> Shouters {
    let mut r = rig_with(&["patina-r8-harness-b"]);
    let a = r.spawn(A, 1.0);
    let b = r.spawn(B, -1.0);
    r.ticks(4);
    Shouters { r, a, b }
}

impl Shouters {
    /// Both shout in the same tick, each `(size, times)`: how many each has raised
    /// since it was spawned (a failed run's are undone), and the caps told so far.
    fn shout(&mut self, a: (i64, i64), b: (i64, i64)) -> (i64, i64, u32) {
        let args = |(size, times): (i64, i64)| {
            let mut v = int(size);
            v.extend(int(times));
            v
        };
        self.r.request(self.a, A, "shout", args(a));
        self.r.request(self.b, B, "shout", args(b));
        self.r.ticks(3);
        let f = self.r.failures();
        eprintln!("shout {a:?} {b:?}: {f:#?}");
        let told = f
            .iter()
            .filter(|(n, _)| n.contains(CAPPED))
            .map(|(_, c)| *c)
            .sum();
        let raised = |r: &mut Rig, e: u64, key: &str| {
            let b = support::part_or_none(&mut r.server, e, &format!("{key}--public"))
                .unwrap_or_default();
            support::ints(&b).first().copied().unwrap_or(0)
        };
        (
            raised(&mut self.r, self.a, A),
            raised(&mut self.r, self.b, B),
            told,
        )
    }
}

#[test]
fn each_mod_raises_up_to_4096_records_a_tick() {
    let mut s = shouters();
    assert_eq!(
        s.shout((10, 4096), (10, 4096)),
        (4096, 4096, 0),
        "each mod's 4,096 in one tick"
    );
    assert_eq!(
        s.shout((10, 4097), (10, 4096)),
        (4096, 8192, 1),
        "one mod's 4,097th fails its run at the raise; the other's 4,096 go"
    );
    s.r.server.shutdown().unwrap();
}

#[test]
fn each_mod_raises_up_to_1_mib_of_arguments_a_tick() {
    let mut s = shouters();
    assert_eq!(
        s.shout((3000, 300), (3000, 300)),
        (300, 300, 0),
        "each mod's 900 KB in one tick, 1.8 MB between them"
    );
    assert_eq!(
        s.shout((3000, 400), (3000, 300)),
        (300, 600, 1),
        "one mod's raises past 1 MiB fail its run at the raise; the other's go"
    );
    s.r.server.shutdown().unwrap();
}
