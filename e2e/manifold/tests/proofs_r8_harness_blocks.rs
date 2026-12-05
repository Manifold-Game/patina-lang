//! Decided rules of blocks whose case only the engine's test hooks set up (decision-
//! proofs, unit r8/harness), on the test mod `tests/mods/patina-r8-harness`
//! (`scripts/harness.pta`):
//!
//! - `a_block_timer_stands_still_while_its_chunk_is_unloaded`: a slow timer's chunk,
//!   saved with the body 3000 blocks off, leaves; twenty seconds later, back with the
//!   body, the timer has not counted, and it counts again.
//! - `an_edit_that_would_wake_water_is_busy_while_the_intake_is_full`.
//! - `an_edit_of_a_cell_a_run_holds_is_busy_until_it_lets_go`.
//! - `a_record_removed_by_remove_component_is_not_kept`.
//! - `a_second_break_before_the_step_keeps_the_later_ones_record`.
//! - `a_restart_between_a_break_and_its_step_raises_no_event`.
//! - `a_second_break_before_the_drop_drops_the_firsts_cells`.
//! - `a_containers_op_in_another_world_space_is_refused_as_other_space`.

mod proofs_r8_harness_rig;
mod support;

use manifold_mod_test::SlotEdit;
use manifold_world::WorldSpaceId;
use proofs_r8_harness_rig::{MOD, Rig, rig};

const DEFAULT: WorldSpaceId = WorldSpaceId::DEFAULT;
const MARK: &str = "patina-r8-harness:mark";
const LOG_BUSY: usize = 0;
const LOG_OTHER: usize = 1;
const LOG_KEPT: usize = 2;
const LOG_BROKEN: usize = 3;
const LOG_LATER: usize = 4;
const LOG_FIRST: usize = 5;
const LOG_NEITHER: usize = 6;
const LOG_GAVE: usize = 7;

fn above(p: [i32; 3]) -> [i32; 3] {
    [p[0], p[1] + 1, p[2]]
}

fn slot(r: &mut Rig, edits: Vec<SlotEdit>) {
    r.server
        .apply_now_as(MOD, DEFAULT, edits)
        .unwrap_or_else(|e| panic!("the slot applies: {e:?}"));
}

fn key(name: &str) -> String {
    format!("{MOD}:{name}")
}

// ---- Timers [B4] --------------------------------------------------------------------

/// Block timers run only while their chunk is loaded [B4]. The harness's autosave
/// waits an hour and a changed chunk stays until it is saved, so the test saves
/// (`save_now`) once the body is far off; a timer that changed its chunk again
/// before it left is saved again.
#[test]
fn a_block_timer_stands_still_while_its_chunk_is_unloaded() {
    let mut r = rig();
    let slow = r.cell_at(3, 3);
    r.put(slow, "slow");
    r.play(5.0);
    let started = r.count(slow);
    assert!(started >= 2, "it counts while loaded: {started}");
    let home = r.at;
    support::place(
        &mut r.server,
        r.body,
        home + glam::Vec3::new(3000.0, 0.0, 0.0),
    );
    r.ticks(4);
    let mut last = r.count(slow);
    let mut left = false;
    'saves: for _ in 0..30 {
        r.server.save_now().unwrap();
        for _ in 0..40 {
            if !r.server.chunk_loaded(DEFAULT, slow).unwrap() {
                left = true;
                break 'saves;
            }
            last = r.count(slow);
            r.ticks(1);
        }
    }
    assert!(left, "the chunk left once saved with nobody near");
    r.play(20.0);
    assert!(
        !r.server.chunk_loaded(DEFAULT, slow).unwrap(),
        "it stayed unloaded"
    );
    support::place(&mut r.server, r.body, home);
    let mut back = false;
    for _ in 0..400 {
        r.ticks(1);
        if r.server.chunk_loaded(DEFAULT, slow).unwrap() && r.prop(slow, "count").is_some() {
            back = true;
            break;
        }
    }
    assert!(back, "the chunk came back with the body");
    let returned = r.count(slow);
    eprintln!("counted {started} loaded, {last} as it left, {returned} back after 20 s away");
    assert!(
        returned - last <= 1,
        "no count while unloaded: {last} as it left, {returned} back (ten periods away)"
    );
    r.play(6.0);
    assert!(r.count(slow) >= returned + 2, "it counts again once loaded");
    r.no_problems();
    r.server.shutdown().unwrap();
}

// ---- Busy [B6] ----------------------------------------------------------------------

/// An edit that would wake water is refused at its call as busy while the world's
/// water intake is full this tick (`fill_water_intake`: work far from every player,
/// up to `WATER_EDIT_PENDING_LIMIT`); with room, the same edit goes through. Each
/// spring puts water above it every 10 ticks.
#[test]
fn an_edit_that_would_wake_water_is_busy_while_the_intake_is_full() {
    let mut r = rig();
    let (a, b) = (r.cell_at(3, 0), r.cell_at(6, 0));
    r.put(a, "spring");
    r.ticks(12);
    let log = r.world_log();
    assert_eq!(log[LOG_BUSY], 0, "with room nothing is busy: {log:?}");
    assert!(log[LOG_OTHER] >= 1, "with room it goes: {log:?}");
    assert_eq!(
        r.block(above(a)),
        Some(key("water")),
        "water above the first"
    );
    // The second spring goes in while there is room (a full intake refuses the
    // engine's own set too), and the intake fills before its first timer.
    r.server.set_block(b, &key("spring")).unwrap();
    r.ticks(1);
    assert_eq!(r.block(b), Some(key("spring")), "the second spring is in");
    assert_ne!(
        r.block(above(b)),
        Some(key("water")),
        "its timer has not run yet"
    );
    let headroom = r.server.fill_water_intake(DEFAULT).unwrap();
    assert_eq!(headroom, 0, "the intake is full");
    r.ticks(12);
    let log = r.world_log();
    eprintln!("log {log:?}");
    assert!(
        log[LOG_BUSY] >= 1,
        "the second spring's edit was busy: {log:?}"
    );
    assert_ne!(r.block(above(b)), Some(key("water")), "no water above it");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// An edit of a cell another run holds (a run that has not finished: `hold_cells`)
/// is refused at its call as busy; once that run lets go, the same edit goes
/// through. The prod puts stone above it every 10 ticks.
#[test]
fn an_edit_of_a_cell_a_run_holds_is_busy_until_it_lets_go() {
    let mut r = rig();
    let prod = r.cell_at(3, 0);
    let held = r.server.hold_cells(DEFAULT, &[above(prod)]).unwrap();
    r.put(prod, "prod");
    r.ticks(12);
    let log = r.world_log();
    assert!(log[LOG_BUSY] >= 1, "busy while held: {log:?}");
    assert_eq!(log[LOG_OTHER], 0, "and nothing else: {log:?}");
    assert_ne!(r.block(above(prod)), Some(key("stone")));
    r.server.release_cells(held).unwrap();
    r.ticks(12);
    let log = r.world_log();
    assert!(log[LOG_OTHER] >= 1, "it goes once let go: {log:?}");
    assert_eq!(r.block(above(prod)), Some(key("stone")));
    r.no_problems();
    r.server.shutdown().unwrap();
}

// ---- Broken records -----------------------------------------------------------------

/// A keep put and used: its mark counts 2.
fn keep_at(r: &mut Rig, at: [i32; 3], uses: u32) -> Vec<u8> {
    r.put(at, "keep");
    for _ in 0..uses {
        r.use_block(at);
        r.ticks(2);
    }
    r.component_at(at, MARK).expect("its mark")
}

/// A record removed by an explicit `remove-component` is not kept, even when the
/// block then breaks in the same commit: the walk of its `on broken` finds none. A
/// keep broken alone, the contrast, is read.
#[test]
fn a_record_removed_by_remove_component_is_not_kept() {
    let mut r = rig();
    let (plain, removed) = (r.cell_at(3, 2), r.cell_at(5, 2));
    let mark = keep_at(&mut r, plain, 1);
    keep_at(&mut r, removed, 1);
    slot(&mut r, vec![SlotEdit::Break { pos: plain }]);
    r.ticks(1);
    assert_eq!(
        r.broken_record(plain, MARK),
        Some(mark),
        "a plain break's is kept"
    );
    let log = r.world_log();
    assert_eq!(log[LOG_KEPT..=LOG_BROKEN], [2, 1], "its on broken read 2");
    r.ticks(1);
    slot(
        &mut r,
        vec![
            SlotEdit::Component {
                pos: removed,
                key: MARK.into(),
                bytes: None,
            },
            SlotEdit::Break { pos: removed },
        ],
    );
    r.ticks(1);
    assert_eq!(
        r.broken_record(removed, MARK),
        None,
        "a record removed explicitly is not kept"
    );
    let log = r.world_log();
    let f = r.failures();
    eprintln!("log {log:?}, failures {f:#?}");
    assert_eq!(log[LOG_KEPT], 2, "its on broken read no 2: {log:?}");
    r.server.shutdown().unwrap();
}

/// A second break at the same cell before the step keeps the later one's record: a
/// keep marked 1 breaks, another marked 3 is put there and breaks, all before one
/// step; every `on broken` of that walk reads 3.
#[test]
fn a_second_break_before_the_step_keeps_the_later_ones_record() {
    let mut r = rig();
    let (at, other) = (r.cell_at(3, 2), r.cell_at(5, 2));
    let first = keep_at(&mut r, at, 0);
    let later = keep_at(&mut r, other, 2);
    assert_ne!(first, later);
    let before = r.world_log();
    slot(&mut r, vec![SlotEdit::Break { pos: at }]);
    slot(
        &mut r,
        vec![SlotEdit::Set {
            pos: at,
            block: key("keep"),
        }],
    );
    slot(
        &mut r,
        vec![SlotEdit::Component {
            pos: at,
            key: MARK.into(),
            bytes: Some(later.clone()),
        }],
    );
    assert_eq!(r.component_at(at, MARK), Some(later.clone()));
    slot(&mut r, vec![SlotEdit::Break { pos: at }]);
    r.ticks(1);
    assert_eq!(
        r.broken_record(at, MARK),
        Some(later),
        "the later one's is kept"
    );
    let log = r.world_log();
    let (kept, broken) = (
        log[LOG_KEPT] - before[LOG_KEPT],
        log[LOG_BROKEN] - before[LOG_BROKEN],
    );
    eprintln!("{broken} on broken runs read {kept} in all");
    assert!(broken >= 1, "its on broken ran");
    assert_eq!(kept, 3 * broken, "every one read the later keep's 3");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The kept records are not saved: a restart between a break and its step raises no
/// `broken` event.
#[test]
fn a_restart_between_a_break_and_its_step_raises_no_event() {
    let mut r = rig();
    let at = r.cell_at(3, 2);
    keep_at(&mut r, at, 0);
    assert_eq!(r.world_log()[LOG_BROKEN], 0);
    slot(&mut r, vec![SlotEdit::Break { pos: at }]);
    let mut r = r.restart();
    r.ticks(10);
    assert_ne!(r.block(at), Some(key("keep")), "the break was saved");
    assert_eq!(r.world_log()[LOG_BROKEN], 0, "no on broken ran");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// A broken block's cells wait for its `on broken`; a second break at the same place
/// before the drop drops the first's. A jar holding ten coins and a stack of two
/// breaks; a second jar put there is given seven coins (by a rule, between the same
/// two ticks) and breaks. Its `on broken` reads the seven; the ten and the stack drop
/// with the seven; nothing is lost or made twice.
#[test]
fn a_second_break_before_the_drop_drops_the_firsts_cells() {
    use manifold_item::cells::CellWire;
    use manifold_item::ops::{CellHost, CellOp, CellRef, ItemOp, RunId, SourceClass, SourceReason};
    use manifold_server_state::items::BlockHostAt;
    use manifold_world::chunk::BlockPos;

    let mut r = rig();
    let at = r.cell_at(3, 3);
    r.put(at, "jar");
    r.use_block(at);
    r.ticks(4);
    let cells = r
        .component_at(at, "manifold-item:cells")
        .expect("the jar's cells");
    let wire = manifold_server_state::items::cells::decode_block_cells(&cells).expect("decodes");
    eprintln!("the first jar holds {wire:?}");
    let (coins, kind) = wire
        .cells
        .iter()
        .find_map(|(k, w)| match w {
            CellWire::Amount { kind, count: 10 } => Some((k.clone(), kind.to_string())),
            _ => None,
        })
        .expect("ten coins");
    let kind_id = r
        .server
        .with_world({
            let kind = kind.clone();
            move |world| {
                world
                    .resource::<manifold_server_state::items::ItemRegs>()
                    .regs
                    .amount_id(&kind)
            }
        })
        .unwrap()
        .expect("the amount kind");
    let ledger = r.ledger().len();
    slot(&mut r, vec![SlotEdit::Break { pos: at }]);
    slot(
        &mut r,
        vec![SlotEdit::Set {
            pos: at,
            block: key("jar"),
        }],
    );
    let address = BlockHostAt::new(DEFAULT, BlockPos::new(at[0], at[1], at[2])).address();
    r.server
        .item_ops_now(
            DEFAULT,
            vec![
                ItemOp::Cell(CellOp::Mint {
                    kind: kind_id,
                    count: 7,
                    source: SourceReason::of(SourceClass::Rule),
                }),
                ItemOp::Cell(CellOp::Put {
                    run: RunId(0),
                    into: CellRef {
                        host: CellHost::Block(address),
                        key: coins,
                    },
                }),
            ],
        )
        .unwrap();
    slot(&mut r, vec![SlotEdit::Break { pos: at }]);
    r.ticks(6);
    let log = r.world_log();
    eprintln!("log {log:?}");
    assert!(log[LOG_LATER] >= 1, "on broken read the seven: {log:?}");
    assert_eq!(log[LOG_FIRST..=LOG_NEITHER], [0, 0], "and never the ten");
    let after = r.ledger();
    for e in &after[ledger..] {
        eprintln!("after: {e}");
    }
    let custody = r
        .server
        .with_world(|world| {
            let store = world.resource::<manifold_server_state::items::ItemCustodyStore>();
            let store = store.0.lock().unwrap();
            store
                .records()
                .map(|rec| format!("{:?} {:?}", rec.spec.purpose, rec))
                .collect::<Vec<_>>()
        })
        .unwrap();
    for c in &custody {
        eprintln!("custody: {c}");
    }
    // A broken block's amounts go to lost-and-found; its stacks lie down where they
    // can, and here (no ground drop declared) go to lost-and-found too.
    let lost: Vec<&String> = custody
        .iter()
        .filter(|c| c.starts_with("LostAndFound"))
        .collect();
    let holds = |n: u32| format!("amount_kinds: {{\"{kind}\": {n}}}");
    assert_eq!(
        lost.iter().filter(|c| c.contains(&holds(10))).count(),
        1,
        "the first's ten, in lost-and-found once: {lost:#?}"
    );
    assert_eq!(
        lost.iter().filter(|c| c.contains(&holds(7))).count(),
        1,
        "the second's seven, in lost-and-found once: {lost:#?}"
    );
    assert_eq!(
        lost.iter()
            .filter(|c| c.contains("kind: \"patina-r8-harness:shard\", count: 2"))
            .count(),
        1,
        "the first's stack, dropped once: {lost:#?}"
    );
    assert_eq!(lost.len(), 3, "nothing else: {lost:#?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

// ---- Block cells in one world space -------------------------------------------------

/// A run's block cells are in one world space, the run's: a block's container in
/// another world space than the default (the annex, open from the start) is refused
/// at the call as `other("other-space")`. The same bin in the default world takes
/// the give.
#[test]
fn a_containers_op_in_another_world_space_is_refused_as_other_space() {
    let mut r = rig();
    let home = r.cell_at(3, 0);
    r.put(home, "bin");
    r.use_block(home);
    r.ticks(3);
    assert_eq!(
        r.world_log()[LOG_GAVE],
        1,
        "the default world's bin took it"
    );
    let annex = r
        .server
        .worlds_of_kind(&key("annex"))
        .unwrap()
        .into_iter()
        .next()
        .expect("the annex is open");
    assert_ne!(annex, DEFAULT);
    let at = [0, 64, 0];
    r.server.view_in(annex, at, 1).unwrap();
    let mut loaded = false;
    for _ in 0..400 {
        r.ticks(1);
        if r.server.chunk_loaded(annex, at).unwrap() {
            loaded = true;
            break;
        }
    }
    assert!(loaded, "the annex's chunk loads");
    r.server.set_block_in(annex, at, &key("bin")).unwrap();
    r.ticks(2);
    assert_eq!(r.server.block_in(annex, at).unwrap(), Some(key("bin")));
    assert!(r.use_in(annex, at), "a handler hears the use");
    r.ticks(3);
    let f = r.failures();
    eprintln!("failures {f:#?}");
    assert!(
        f.iter().any(|(n, _)| n.contains("other-space")),
        "refused as other-space: {f:#?}"
    );
    assert_eq!(r.log_in(annex)[LOG_GAVE], 0, "the annex's bin took nothing");
    r.server.shutdown().unwrap();
}
