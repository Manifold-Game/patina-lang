//! Decided rules of block reads that only a running engine shows (decision-proofs,
//! unit r5/proofs-e2e), on the test mod `tests/mods/patina-proofs-e`
//! (`scripts/blocks.pta`, its block `patina-proofs-e:stone`):
//!
//! - `block_at_and_count_read_this_ticks_edits`: a stone set in a run is read back by
//!   `world.block_at` and counted by `world.count` in the same run.
//! - `an_area_too_big_or_not_loaded_fails_the_run`: a count over a sphere of more
//!   than 32,768 cells, or over a column reaching far above what is loaded, fails the
//!   run; a small sphere's doesn't.

mod proofs_e_rig;
mod support;

use proofs_e_rig::{int, rig};

#[test]
fn block_at_and_count_read_this_ticks_edits() {
    let mut r = rig();
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, m, "mason", "build", vec![], false).unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("{n:#?}");
    // [seen, counted, asked]
    assert_eq!(
        r.ints(m, "mason--public"),
        [1, 1, 0],
        "the run's own stone read and counted: {n:#?}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn an_area_too_big_or_not_loaded_fails_the_run() {
    let mut r = rig();
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, m, "mason", "build", vec![], false).unwrap();
    r.ticks(4);
    r.request(ada, m, "mason", "ask", int(0), false).unwrap();
    r.ticks(4);
    assert_eq!(
        r.ints(m, "mason--public")[2],
        2,
        "a small sphere: one stone"
    );
    r.no_problems();
    r.request(ada, m, "mason", "ask", int(1), false).unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(n.len(), 1, "a sphere of 38,000 cells fails the run");
    assert!(n[0].contains("32768 cells at most"), "{n:#?}");
    r.request(ada, m, "mason", "ask", int(2), false).unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(n.len(), 2, "a column into what isn't loaded fails the run");
    assert!(n[1].contains("blocks.pta:28:"), "at the count: {n:#?}");
    assert!(n[1].contains("not loaded"), "{n:#?}");
    assert_eq!(r.ints(m, "mason--public")[2], 2, "both undone");
    r.server.shutdown().unwrap();
}
