//! Decided rules of protections and of waits while their owner is away, which only a
//! running engine shows (decision-proofs, unit r6/proofs-1), on the test mod
//! `tests/mods/patina-proofs-f` (`scripts/wards.pta`):
//!
//! - `protections_are_keyed_by_their_area_and_a_column_reaches_the_engine_as_boxes`:
//!   a box protected, then a column (a different area: added beside it), then the
//!   box again (the same area: replaced, its new words kept), then two boxes in one
//!   run (both added). The column's boxes cover exactly its cells.
//! - `a_seals_paused_call_lets_it_go_after_a_restart`: a call protects an area, waits
//!   four seconds and lets it go; the server restarts while it waits, and the call,
//!   saved with the world, lets the seal go after the restart.
//! - `an_every_keeps_its_place_while_its_player_is_away`: a timer on a player's body
//!   runs nothing while the player is away, and back after its time runs once, at the
//!   same place in its interval as before, never twice to make up.
//! - `a_kept_sphere_and_column_come_back_by_case` (`scripts/keeps.pta`): a sphere and a
//!   column kept in `Area?` vars, saved and loaded through a restart, are equal to the
//!   same areas made again, the sphere still matching `.sphere` and the column not
//!   equal to the sphere.

mod proofs_f_rig;
mod support;

use proofs_f_rig::{int, rig, rig_with};

/// The cells of a column of `radius` and `height` on `base`.
fn column(base: [i32; 3], radius: i32, height: i32) -> Vec<[i32; 3]> {
    let mut out = Vec::new();
    for dx in -radius..=radius {
        for y in 0..height {
            for dz in -radius..=radius {
                if dx * dx + dz * dz <= radius * radius {
                    out.push([base[0] + dx, base[1] + y, base[2] + dz]);
                }
            }
        }
    }
    out.sort();
    out
}

#[test]
fn protections_are_keyed_by_their_area_and_a_column_reaches_the_engine_as_boxes() {
    let mut r = rig();
    let w = r.spawn("warden", 1.0);
    r.ticks(4);
    let ada = r.ada();
    let here = support::position(&mut r.server, w);
    let up = [
        here.x.floor() as i32,
        here.y.floor() as i32 + 5,
        here.z.floor() as i32,
    ];
    let pair = vec![up, [up[0] + 1, up[1], up[2]]];
    let mut step = |r: &mut proofs_f_rig::Rig, n: i64| {
        r.request(ada, w, "warden", "ward", int(n), false).unwrap();
        r.ticks(4);
        r.no_problems();
        assert_eq!(r.ints(w, "warden--public"), [n], "step {n} ran");
        r.protections()
    };
    let p = step(&mut r, 1);
    assert_eq!(p.len(), 1, "{p:#?}");
    assert_eq!(p[0].1, pair, "the box: {p:#?}");
    let first_words = p[0].0.clone();

    let p = step(&mut r, 2);
    eprintln!("{p:#?}");
    assert_eq!(p.len(), 2, "a different area is added beside it: {p:#?}");
    let col = p
        .iter()
        .find(|(why, _)| why.contains("column") || why.contains("A column"))
        .or_else(|| p.iter().find(|(_, cells)| *cells != pair))
        .expect("the column");
    assert_eq!(
        col.1,
        column([up[0] + 10, up[1], up[2]], 1, 3),
        "the column's boxes cover its cells"
    );

    let p = step(&mut r, 3);
    assert_eq!(p.len(), 2, "the same area replaces: {p:#?}");
    let boxed: Vec<_> = p.iter().filter(|(_, cells)| *cells == pair).collect();
    assert_eq!(boxed.len(), 1, "{p:#?}");
    assert_ne!(boxed[0].0, first_words, "its new words: {p:#?}");

    let p = step(&mut r, 4);
    assert_eq!(p.len(), 4, "two areas in one run, both added: {p:#?}");
    r.server.shutdown().unwrap();
}

#[test]
fn a_seals_paused_call_lets_it_go_after_a_restart() {
    let mut r = rig();
    let s = r.spawn("seal", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, s, "seal", "seal", vec![], false).unwrap();
    r.ticks(4);
    assert_eq!(r.ints(s, "seal--public"), [1], "sealed, waiting");
    assert_eq!(r.protections().len(), 1, "the seal");
    let lasting = r.durable(s);
    r.no_problems();

    let mut r = r.restart_after(std::time::Duration::from_millis(0));
    let s = r.by_id(lasting).expect("the seal's entity is back");
    assert_eq!(r.ints(s, "seal--public"), [1], "still waiting");
    assert_eq!(
        r.protections().len(),
        1,
        "the seal was saved with the world"
    );
    r.play(5.0);
    assert_eq!(
        r.ints(s, "seal--public"),
        [2],
        "the call woke after the restart"
    );
    assert!(r.protections().is_empty(), "and let the seal go");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn an_every_keeps_its_place_while_its_player_is_away() {
    let mut r = rig_with(
        &["patina-proofs-f:pulse", "patina-proofs-f:pulse--public"],
        &[],
        &[],
    );
    let rate = r.rate() as u64;
    let body = r.body;
    let beats = |r: &mut proofs_f_rig::Rig, body: u64| r.ints(body, "pulse--public")[0];
    // The world ticks the timer ran at.
    let mut ran = Vec::new();
    let mut last = beats(&mut r, body);
    for _ in 0..(3 * rate) {
        r.ticks(1);
        let b = beats(&mut r, body);
        assert!(b - last <= 1, "one run a tick at most");
        if b != last {
            ran.push(r.server.tick());
        }
        last = b;
    }
    assert!(ran.len() >= 2, "it runs each second: {ran:?}");
    let place = ran[0] % rate;
    assert!(ran.iter().all(|t| t % rate == place), "{ran:?}");
    let lasting = r.durable(body);

    // Away for five and a half seconds.
    // Another player stands in as the rig's client while she is away.
    let identity = r.player.identity();
    let bo = r.server.join("bo").expect("bo joins");
    std::mem::replace(&mut r.player, bo).leave();
    for _ in 0..400 {
        r.ticks(1);
        if !r.alive(body) {
            break;
        }
    }
    assert!(!r.alive(body), "the body left with her");
    let away = 5 * rate + rate / 2;
    r.ticks(away as u32);

    let back = r.server.join_as("ada", &identity).expect("ada joins again");
    std::mem::replace(&mut r.player, back).leave();
    let mut body = None;
    for _ in 0..400 {
        r.ticks(1);
        if let Some(b) = r.by_id(lasting) {
            body = Some(b);
            break;
        }
    }
    let body = body.expect("her body is back");
    let start = beats(&mut r, body);
    assert_eq!(start, last, "nothing ran while she was away");
    let mut after = Vec::new();
    let mut last = start;
    for _ in 0..(3 * rate) {
        r.ticks(1);
        let b = beats(&mut r, body);
        assert!(b - last <= 1, "never twice to make up: {b} after {last}");
        if b != last {
            after.push(r.server.tick());
        }
        last = b;
    }
    eprintln!("before {ran:?}, after {after:?}, rate {rate}");
    assert!(after.len() >= 2, "it runs again: {after:?}");
    assert!(
        after.iter().all(|t| t % rate == place),
        "at the same place in its interval: {after:?} vs {ran:?}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_kept_sphere_and_column_come_back_by_case() {
    let mut r = rig();
    let k = r.spawn("keepsake", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, k, "keepsake", "keep", vec![], false)
        .unwrap();
    r.ticks(4);
    r.request(ada, k, "keepsake", "check", vec![], false)
        .unwrap();
    r.ticks(4);
    assert_eq!(r.ints(k, "keepsake--public"), [1111], "kept");
    let lasting = r.durable(k);
    r.no_problems();

    let mut r = r.restart_after(std::time::Duration::from_millis(0));
    let k = r.by_id(lasting).expect("the keepsake is back");
    let ada = r.ada();
    r.request(ada, k, "keepsake", "check", vec![], false)
        .unwrap();
    r.ticks(4);
    assert_eq!(
        r.ints(k, "keepsake--public"),
        [1111],
        "loaded: each the same area, by its case"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}
