//! Decided rules of `world.fill`, which only a running engine shows (decision-proofs,
//! unit r6/proofs-1), on the test mod `tests/mods/patina-proofs-f`
//! (`scripts/fills.pta`; the mod uses `build.edit` but not `build.act-as-player`):
//!
//! - `a_fill_acts_as_the_player_who_caused_the_run_else_the_mod`: a fill in a run a
//!   player's request caused acts as the player, which the mod may not do, so it is
//!   refused; the same fill in a timer's run acts as the mod and fills the cells.
//! - `a_refusal_at_the_call_doesnt_pause`: the refused fill's wait fails in the run
//!   that asked, in the tick it runs; nothing is left paused.
//! - `a_refusals_words_are_the_protections_own_case_and_code_or_the_cases_name`:
//!   `protected` says the protection's own words, `not-permitted` its node after the
//!   case's name, `unloaded` (which carries nothing) its name.

mod proofs_f_rig;
mod support;

use proofs_f_rig::{MOD, PACK, Rig, int, rig};

const SLAB: &str = "patina-proofs-f:slab";

/// The two cells the mason fills (aim 1): three above it, it and east of it.
fn above(r: &mut Rig, mason: u64) -> Vec<[i32; 3]> {
    let h = support::position(&mut r.server, mason);
    let (x, y, z) = (h.x.floor() as i32, h.y.floor() as i32, h.z.floor() as i32);
    vec![[x, y + 3, z], [x + 1, y + 3, z]]
}

/// What the mason's last refusal said, as it printed it.
fn said(r: &mut Rig) -> Vec<String> {
    r.log()
        .into_iter()
        .map(|(_, w)| w)
        .filter(|w| w.contains("refused: "))
        .collect()
}

/// The mason's run of the fill as the mod: armed by a request, run by its timer.
fn as_the_mod(r: &mut Rig, mason: u64, aim: i64) {
    let ada = r.ada();
    r.request(ada, mason, "mason", "arm", int(aim), false)
        .unwrap();
    r.play(1.0);
}

#[test]
fn a_fill_acts_as_the_player_who_caused_the_run_else_the_mod() {
    let mut r = rig();
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let cells = above(&mut r, m);
    let ada = r.ada();
    // [outcome, count]
    r.request(ada, m, "mason", "pave", int(1), false).unwrap();
    r.ticks(4);
    assert_eq!(r.ints(m, "mason--public"), [2, 0], "as ada: refused");
    let words = said(&mut r);
    assert!(
        words
            .last()
            .is_some_and(|w| w.contains("not-permitted: build.act-as-player")),
        "the mod may not act as her: {words:#?}"
    );
    for c in &cells {
        assert_ne!(r.server.block_at(*c).unwrap().as_deref(), Some(SLAB));
    }

    as_the_mod(&mut r, m, 1);
    assert_eq!(r.ints(m, "mason--public"), [1, 2], "as the mod: filled");
    for c in &cells {
        assert_eq!(
            r.server.block_at(*c).unwrap().as_deref(),
            Some(SLAB),
            "at {c:?}"
        );
    }
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_refusal_at_the_call_doesnt_pause() {
    let mut r = rig();
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, m, "mason", "pave", int(1), false).unwrap();
    // One tick: the request's run, and in it the wait's failure.
    r.ticks(1);
    assert_eq!(
        r.ints(m, "mason--public"),
        [2, 0],
        "the wait failed in the run that asked"
    );
    assert!(
        support::tasks(&mut r.server, MOD).is_empty(),
        "nothing paused"
    );
    // A fill the engine takes pauses until it is done.
    let ada = r.ada();
    r.request(ada, m, "mason", "arm", int(1), false).unwrap();
    let mut paused = false;
    for _ in 0..40 {
        r.ticks(1);
        if r.ints(m, "mason--public")[0] == 1 {
            break;
        }
        paused |= !support::tasks(&mut r.server, MOD).is_empty();
    }
    assert!(paused, "the fill taken paused its call");
    assert_eq!(r.ints(m, "mason--public")[0], 1, "and it woke filled");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_refusals_words_are_the_protections_own_case_and_code_or_the_cases_name() {
    let mut r = rig();
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let cells = above(&mut r, m);
    let (a, z) = (cells[0], cells[1]);
    // Another mod's claim over the cells, a node nobody holds.
    r.server
        .with_world(move |world| {
            use manifold_mod_types::contract::{BlockBox, BlockPos as Cell, VolumeRef};
            use manifold_server_state::protections::Protections;
            let claim = manifold_wasm_host_core::capability::protections::GuestProtection {
                volume: VolumeRef::World(*manifold_world::WorldSpaceId::DEFAULT.as_bytes()),
                boxes: vec![BlockBox::new(
                    Cell {
                        x: a[0],
                        y: a[1],
                        z: a[2],
                    },
                    Cell {
                        x: z[0],
                        y: z[1],
                        z: z[2],
                    },
                )],
                node: format!("{PACK}.claim"),
                reason: manifold_l10n_types::LocalizedText {
                    key: format!("{PACK}.keep-out"),
                    args: Vec::new(),
                },
                until_restart: false,
            };
            if !world.contains_resource::<Protections>() {
                world.insert_resource(Protections::default());
            }
            world
                .resource_mut::<Protections>()
                .set(PACK, vec![claim], |_| true)
                .unwrap();
        })
        .unwrap();

    as_the_mod(&mut r, m, 1);
    assert_eq!(r.ints(m, "mason--public")[0], 2, "refused");
    let words = said(&mut r);
    assert!(
        words
            .last()
            .is_some_and(|w| w.ends_with(&format!("refused: {PACK}.keep-out"))),
        "protected: the protection's own words: {words:#?}"
    );

    let ada = r.ada();
    r.request(ada, m, "mason", "pave", int(1), false).unwrap();
    r.ticks(4);
    let words = said(&mut r);
    assert!(
        words
            .last()
            .is_some_and(|w| w.ends_with("refused: not-permitted: build.act-as-player")),
        "a case with a code: the case, then the code: {words:#?}"
    );

    as_the_mod(&mut r, m, 2);
    assert_eq!(r.ints(m, "mason--public")[0], 2, "refused");
    let words = said(&mut r);
    assert!(
        words.last().is_some_and(|w| w.ends_with("refused: unloaded")),
        "a case with nothing: its name: {words:#?}"
    );
    assert_eq!(words.len(), 3, "{words:#?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}
