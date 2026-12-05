//! Decided rules of `world.fill`, which only a running engine shows (decision-proofs,
//! unit r6/proofs-1), on the test mod `tests/mods/patina-proofs-f`
//! (`scripts/fills.pta`; the mod uses `build.edit` but not `build.act-as-player`):
//!
//! - `a_fill_acts_as_the_mod_in_a_call_nobody_caused`: a block's fill in a call its
//!   placing by nobody started acts as the mod and fills the cells; so does one in a
//!   call a player's use started (a fill is waited, so always in a started call, and
//!   a started call's runs are caused by nobody), though the mod may not act as a
//!   player; and an entity's, in a call a player's request started.
//! - `a_refusal_at_the_call_doesnt_pause`: a fill refused at the call fails its wait
//!   without the call ever pausing; one the engine takes pauses until it is done.
//! - `a_refusals_words_are_the_protections_own_case_and_code_or_the_cases_name`:
//!   `protected` says the protection's own words, `other` its code after the case's
//!   name, `unloaded` (which carries nothing) its name.
//! - `a_requests_own_edit_acts_as_the_mod`: a request's run, though a player caused
//!   it, sets a block as the mod (the decided rule, as that player, is not built for
//!   an entity's code).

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

/// The cell `dx` east of the player's feet, at floor level.
fn cell(r: &mut Rig, dx: i32) -> [i32; 3] {
    let at = r.at;
    [
        at.x.floor() as i32 + dx,
        at.y.floor() as i32,
        at.z.floor() as i32 + 2,
    ]
}

/// The two cells a trowel at `at` fills.
fn over(at: [i32; 3]) -> Vec<[i32; 3]> {
    vec![[at[0], at[1] + 3, at[2]], [at[0] + 1, at[1] + 3, at[2]]]
}

/// A property of the block at `pos`, as the engine says it.
fn prop(r: &mut Rig, pos: [i32; 3], name: &'static str) -> Option<String> {
    r.server
        .with_world(move |world| {
            let registry = {
                let resources = world.resources_ref();
                std::sync::Arc::clone(
                    &*resources.get::<std::sync::Arc<manifold_world::BlockRegistry>>(),
                )
            };
            let value = manifold_server_state::script_edit::block_at(
                world,
                manifold_world::WorldSpaceId::DEFAULT,
                manifold_world::BlockPos::new(pos[0], pos[1], pos[2]),
            )?;
            registry.prop_text(value, name)
        })
        .unwrap()
}

/// The player uses the block at `pos`, as the engine queues a use.
fn use_block(r: &mut Rig, pos: [i32; 3]) {
    let (peer, body) = (r.peer, r.body);
    let body = (body, r.durable(body));
    let heard = r
        .server
        .with_world(move |world| {
            let at = manifold_world::BlockPos::new(pos[0], pos[1], pos[2]);
            let space = manifold_world::WorldSpaceId::DEFAULT;
            let value = manifold_server_state::script_edit::block_at(world, space, at)
                .expect("a block there");
            manifold_server_state::block_events::queue_use(world, space, at, value, body, peer)
        })
        .unwrap();
    assert!(heard, "a handler hears the use");
}

/// Whether a paused call waits on an event: a fill's end.
fn waits_on_an_event(tasks: &[(u64, manifold_server_state::guest_tasks::TaskRecord)]) -> bool {
    tasks.iter().any(|(_, t)| !t.events.is_empty())
}

const TROWEL: &str = "patina-proofs-f:trowel";

#[test]
fn a_fill_acts_as_the_mod_in_a_call_nobody_caused() {
    let mut r = rig();
    // Placed by nobody: the mod's call fills.
    let at = cell(&mut r, 3);
    r.server.set_block(at, TROWEL).unwrap();
    r.ticks(10);
    assert_eq!(
        prop(&mut r, at, "filled").as_deref(),
        Some("true"),
        "as the mod"
    );
    for c in over(at) {
        assert_eq!(
            r.server.block_at(c).unwrap().as_deref(),
            Some(SLAB),
            "at {c:?}"
        );
    }

    // Used by ada: the call her use started fills as the mod too (as her, it would be
    // refused: the mod may not act as a player).
    use_block(&mut r, at);
    r.ticks(10);
    let log: Vec<String> = r.log().into_iter().map(|(_, w)| w).collect();
    assert_eq!(
        log,
        ["filled: 2", "filled: 0"],
        "both filled, nothing refused"
    );

    // An entity's code acts as the mod, a call a request started included.
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, m, "mason", "pave", int(1), false).unwrap();
    r.ticks(10);
    assert_eq!(
        r.ints(m, "mason--public"),
        [1, 2],
        "the mason's fill as the mod"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_refusal_at_the_call_doesnt_pause() {
    let mut r = rig();
    // Refused at the call: placed in reach of a far, unloaded cell.
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, m, "mason", "pave", int(2), false).unwrap();
    let mut ticks = 0;
    while r.ints(m, "mason--public")[0] == 0 {
        assert!(ticks < 40, "the wait never failed");
        r.ticks(1);
        ticks += 1;
        let t = support::tasks(&mut r.server, MOD);
        assert!(
            !waits_on_an_event(&t),
            "nothing paused on the fill, tick {ticks}: {t:#?}"
        );
    }
    assert_eq!(r.ints(m, "mason--public")[0], 2, "the wait failed");
    // A fill the engine takes pauses until it is done.
    r.request(ada, m, "mason", "pave", int(1), false).unwrap();
    let mut paused = false;
    for _ in 0..40 {
        r.ticks(1);
        if r.ints(m, "mason--public")[0] == 1 {
            break;
        }
        paused |= waits_on_an_event(&support::tasks(&mut r.server, MOD));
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

    as_the_mod(&mut r, m, 3);
    assert_eq!(r.ints(m, "mason--public")[0], 2, "refused");
    let words = said(&mut r);
    assert!(
        words
            .last()
            .is_some_and(|w| w.ends_with("refused: other: too-large")),
        "a case with a code: the case, then the code: {words:#?}"
    );

    as_the_mod(&mut r, m, 2);
    assert_eq!(r.ints(m, "mason--public")[0], 2, "refused");
    let words = said(&mut r);
    assert!(
        words
            .last()
            .is_some_and(|w| w.ends_with("refused: unloaded")),
        "a case with nothing: its name: {words:#?}"
    );
    assert_eq!(words.len(), 3, "{words:#?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// A request's run is a run a player caused; its own `set_block` (not in a started
/// call) shows whom it acts as: as the player, the mod (which may not act as a player)
/// would be refused and the block not set.
#[test]
fn a_requests_own_edit_acts_as_the_mod() {
    let mut r = rig();
    let m = r.spawn("mason", 1.0);
    r.ticks(4);
    let h = support::position(&mut r.server, m);
    let at = [
        h.x.floor() as i32,
        h.y.floor() as i32 + 5,
        h.z.floor() as i32,
    ];
    let ada = r.ada();
    r.request(ada, m, "mason", "place", vec![], false).unwrap();
    r.ticks(6);
    let placed = r.server.block_at(at).unwrap();
    eprintln!("placed {placed:?}, mason {:?}", r.ints(m, "mason--public"));
    assert_eq!(placed.as_deref(), Some(SLAB), "set as the mod");
    assert_eq!(r.ints(m, "mason--public")[1], 9);
    r.no_problems();
    r.server.shutdown().unwrap();
}
