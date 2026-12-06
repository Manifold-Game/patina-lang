//! Nothing unused costs a byte (Q15): a mod with no map, request, moment, item call
//! or failure that carries values is byte for byte what it was before rung 10 built
//! them. The nova, the belt and the grapple hold their own pins
//! (`freeze_backend.rs`, `grapple.rs`); these are the coin mod and the towers,
//! measured at the rung's start (`a718f60`: 35,045 and 75,598 bytes) and at its
//! head. The towers are as they were. The coin mod is 6 bytes more, in the reload
//! shape its component carries and in no code: the line for `balance` says it
//! holds coins (` coins`), since a save that removes it is now refused (Q10).
//! That rule is the coin mod's too.
//!
//! From engine `dc0f507761` each component declaration ends with its collections'
//! default records (E9a), none here, a byte each: the coin mod 18 bytes more and
//! the towers 66 (35,069 and 75,664 for rung 10's compiler at `11e5edc` against
//! that engine). And the coin mod is 6 bytes more again, for what it uses: a call
//! on another entity of a purse function that uses only amounts leaves the
//! caller's frames where they are (an amount's call runs no code of a mod's, so
//! such a function stays on its entity), and its guard compares the two entities
//! instead of always answering yes. And 107 more again: none of an amount is a held
//! value of the glue's own (the engine refuses to mint, take or split 0), so a
//! split of 0 coins, as the auction's fee on a price under 10, gives none and
//! doesn't fail the run (Q1).
//!
//! From engines `538e84f47` and `6ca32c3db` (rung 11's E6 to E8, then E2, E3 and
//! 3b) the coin mod is 1,156 bytes more and the towers 1,165 (35,182 and 75,664
//! before them), in the contract the component carries, not in its code: this
//! compiler at `56d2a54`, which gave 35,182 and 75,664 against engine
//! `f2c04f991`, gives 36,338 and 76,829 against `3767329359`.
//!
//! In rung 11 the coin mod is 320 bytes more (36,658): an amount call the engine
//! refuses with words of its own (`other("unknown-target")`, `not-permitted`'s
//! reason) now says them after this compiler's, as the rule for every host call's
//! answer has it (decisions, Failure: what was refused and the engine's reason).
//! Before, those words were dropped. Re-set by the orchestrator for that cause,
//! 2026-11-16. The towers make no amount call: as they were.
//!
//! In rung 13 (after engine stage 2) a mod walks only the kinds of host event it
//! declares, so the engine adding a kind moves none of its bytes: the coin mod is
//! 32,754 and the towers 72,901 (36,751 and 76,922 against engine `ff43d974f7`,
//! whose kind 30 grew every mod by 93). Re-set by the orchestrator for that cause,
//! 2026-11-17.
//! Fails without an engine.

mod review_driver_support;
use std::sync::Arc;

use patina_manifold::Backend;
use review_driver_support::{backend, scripts, session_of, with_more_host_events};

fn size(name: &str) -> Option<usize> {
    Some(size_with(&backend()?, name))
}

fn size_with(backend: &Arc<Backend>, name: &str) -> usize {
    // What its `mod.toml` depends on: the towers build on base packs (ladder-on-base).
    let mut s = session_of(backend, name);
    let b = s.save(&scripts(name));
    let linked = b.linked.as_ref().unwrap_or_else(|| {
        panic!(
            "{name} builds: {:?}",
            b.diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    });
    linked.component.len()
}

/// A mod walks only the kinds of host event it declares it hears: the engine
/// adding a kind moves no mod's bytes (rung 13, after engine stage 2). The coin
/// mod and the towers hear entity events, the hill world events; a block's are in
/// `blocks.rs`.
#[test]
fn a_mods_bytes_do_not_grow_with_the_engines_kinds_of_host_event() {
    let (Some(real), Some(more)) = (backend(), with_more_host_events(8)) else {
        return;
    };
    for name in ["patina-coin", "patina-towers", "patina-koth"] {
        let (a, b) = (size_with(&real, name), size_with(&more, name));
        eprintln!("{name}: {a} against the engine, {b} with eight more kinds");
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn the_coin_mod_and_the_towers_are_as_they_were() {
    let (Some(coin), Some(towers)) = (size("patina-coin"), size("patina-towers")) else {
        return;
    };
    eprintln!("patina-coin {coin}, patina-towers {towers}");
    // From engine `07155eef37` (E13): a player found directly, not in the list of
    // everyone connected. The coin mod 16 bytes less; the towers 285 more, since
    // their two lookups (a body's player, a kept player by lasting id) shared one
    // `players` import and now import `player-of` and `player-by-id`: the trade
    // for lookups constant in the players connected. Re-set by the orchestrator,
    // 2026-11-17 (32,754 and 72,901 before).
    // From engine `8593242cec` (D07) the declarations are v16 and end with the
    // payload shapes a mod was built against: an empty list, a byte each (32,738
    // and 73,186 before). Re-pinned by the batch integration, 2026-11-19.
    // N06: each claims the payload shapes its code reads, 39 bytes and the id's
    // length each: the coin `entity-batch-results`, `entity-op` and `host-events`
    // (157), the towers those, `due-tasks`, `task-pause` and `task-spawn` (303)
    // (32,739 and 73,187 before).
    // From perf-opt-1 (2026-11-19) the optimiser folds their code: the coin mod 30
    // bytes less, the towers 434 (32,738 and 73,186 before); then the towers' int
    // operations with a constant operand check only what can overflow, and their
    // `div` and `%` by a power of two are a shift and a mask: 90 less (72,752 before).
    // Then the coin mod's small functions are inlined where they are called: 33 more
    // (32,708 before).
    // Batch B (2026-11-19): perf-opt-1's figures (against `d3bc73a70b`) plus D07's
    // byte and the N06 claims above, against `ef041bfd4f`.
    // defects-c, 2026-11-19 (32,899 and 72,966 before): a reading the engine
    // refuses fails the run in its words (D50), the coin 231 bytes, the towers 527
    // (their players' lookups, a paused call's owner, entities found again); the
    // allocator says why it failed, and `cabi_realloc` has its own that only traps
    // (D61), 196 each; the towers' wait sites name their functions, which the
    // engine names a resumed call by (D54), 66.
    // D09 (33,326 and 73,755 before): built with no ledger, every part is a draft of
    // 1, which the shape the component carries marks and the declarations list (the
    // engine's E1): the coin 133 bytes, the towers 440.
    // Batch D (74,195 before, engine bulk-5): lang-core-2's fix of a string kept
    // across a wait (`f33164b`), the towers 26 bytes fewer; the coin as it was.
    // perf/cost-items (2026-11-21; 33,459 and 74,169 before): each asset setting kept
    // as its id until code reads it (criterion 4's C05), the coin 72 bytes and the
    // towers 167 (each the mods with one: a resolver, the check at each read, the
    // decoder keeping the id); then the write-back's compare eight bytes at a time,
    // then four (C04), 83 each.
    // screens-text-1 I2 (33,459 and 74,169 before): a text is the engine's message
    // (C11), a literal its key: the coin 63 bytes fewer; the towers' waves name
    // their number as an argument, 19 more.
    // Batch M (2026-11-21): the two joined, the cost items' then the text's (33,551 and
    // 74,438); then engine bulk-16, whose declarations end with `item_scopes` (an item
    // component's handler scopes, added to v16 in place), which a mod with none writes
    // as an empty list: one byte each. Then engine bulk-17 (33,552 and 74,439 before): a
    // handler's entity kinds from bit 64 (the wide handler mask), so the mask holding one
    // is a varint 32 bits longer: the coin 4 bytes, the towers 5.
    // ladder-on-base (2026-11-21; 74,444 before): the towers build on base-vitals'
    // Health, base-logic's Button and base-items' CoinPurse across mods, their own
    // copies' code gone, 4,463 bytes fewer.
    // ladder-on-base's cross-mod fuel (2026-11-22; 69,981 before): the guard around a
    // dependency's function is a constant in a mod that offers no trait, 6 bytes fewer.
    // D01 (defects-j, 2026-11-22; 69,975 before): on an engine with `tick_limit_refused`,
    // the towers' searches fail a `too-large` in longer words and their timers test a
    // tick's limit as the code `tick-limit`, 120 bytes more; the coin searches nothing.
    // Engine bulk-20 (batch U; 33,556 and 70,095 before): the declarations'
    // `component_catch_ups` (catchup-countdown E-C1), an empty list: one byte each.
    // m3-waiting-calls (editor-r16, batch U; 70,096 before): the towers 15 bytes fewer,
    // measured at its merge against bulk-20; a shrink, taken as measured.
    // reach (O8, 2026-12-04; 70,081 before): `world` is the world the towers' entity
    // is in, asked of the engine's `space-of` once (`patina.host.here.space`) for
    // the entity each run keeps, and a spawn writes that world's id: 875 bytes more
    // (the `world-spaces` import, the lookup, and each world read's call); the coin
    // reads no world. Re-pinned under the owner's delegation.
    // gaps/engine-backed M7 (2026-12-04; 33,557 and 70,956 before): a player's `tell`
    // takes a style (`as:`) and a time (`for:`, turned into the engine's
    // milliseconds) as the world's and a team's do, its glue built the same way: the
    // coin 234 bytes more, the towers 100.
    // r5/engine-fixes (2026-12-05; 71,056 before): a setting pointing at a placed
    // thing is the engine's entity reference, decoded as a handle and then the lasting
    // id, and a read of one unset or gone fails the run naming it: the towers, whose
    // waves read a marker, a road and a lever, 370 bytes more; the coin has none.
    // r8/quests (Q37, 2026-12-05; 71,426 before): a call to a dependency's component
    // asks first whether the entity carries it, and fails the run in the engine's
    // words when it doesn't (the engine refuses one only once the run has read the
    // component): the towers, which call base-vitals', base-logic's and base-items'
    // components, 181 bytes more; the coin calls none.
    // r8/run-actor (B6, the owner's Q34, 2026-12-05; 33,791 and 71,426 before): both
    // call other mods' functions, so a use's run keeps its player (`player-of`), each
    // call carries them (`calls.carry-player`), and the entries other mods call take
    // the player they carry (`calls.run-player`): the coin 147 bytes more, the towers
    // 992.
    // The r8 integration (2026-12-05): both merged, each mod's growth the sum of the
    // two, measured: the coin 147 (run-actor's alone), the towers 181 + 992.
    // r9/answers (R8-4, owner 2026-12-05; 72,599 before): the engine refuses a call to
    // a component the entity lacks whether or not the run read it, so r8/quests'
    // has-check before the call is gone: the towers 181 bytes fewer; the coin as it was.
    // r9/calls (2026-12-05; 33,938 before): the coin's calls are of its own
    // components on other entities, which are no calls into another mod, so it keeps
    // no player for them: 147 bytes fewer, run-actor's growth undone. The towers call
    // other mods and are as they were.
    // The r9 integration (2026-12-05): both merged, each its own mod's change: the
    // coin r9/calls' 147 fewer, the towers r9/answers' 181 fewer, measured.
    assert_eq!((coin, towers), (33_791, 72_418));
}

/// E13 (feature `player_lookup`): a mod built against an engine that finds one
/// player directly carries none of the old scan. The choice is made when the
/// module is built, from the host's features: the towers (a body's player, and a
/// kept player by lasting id) import `player-of` and `player-by-id`, and no
/// `players` list of everyone connected.
#[test]
fn a_player_is_found_directly_with_no_list_of_everyone() {
    use wasmparser::{Parser, Payload, TypeRef};
    let Some(backend) = backend() else { return };
    assert!(
        backend.resolved.player_lookup,
        "the engine has E13's lookups"
    );
    let name = "patina-towers";
    let mut s = session_of(&backend, name);
    let b = s.save(&scripts(name));
    let linked = b.linked.as_ref().expect("the towers link");
    let mut entity = Vec::new();
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::ImportSection(r) = p.unwrap() {
            for i in r.into_imports() {
                let i = i.unwrap();
                if i.module.starts_with("manifold:entity/entity")
                    && matches!(i.ty, TypeRef::Func(_))
                {
                    entity.push(i.name.to_string());
                }
            }
        }
    }
    eprintln!("the towers' entity imports: {entity:?}");
    assert!(!entity.iter().any(|n| n == "players"), "{entity:?}");
    for direct in ["player-of", "player-by-id"] {
        assert!(entity.iter().any(|n| n == direct), "{direct}: {entity:?}");
    }
}
