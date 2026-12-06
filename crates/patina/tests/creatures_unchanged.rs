//! Nothing unused costs a byte (rung 12, spec section 4): a mod with no hook, no
//! brain call, no `Carrier`, no `given`, no `Container` and no `Outcome` is byte for
//! byte what `main` builds. The test mods are built as `patina build` builds them
//! (their folders, with the mods they depend on given), and each one's component
//! and its shipped form (without the names) are pinned at what `main` (`be904c2`)
//! gives against the same engine; the crops, which carry the e2e's test-only blocks,
//! are gated instead (`GATED`, since batch F). Fails without an engine.

mod review_driver_support;

use std::path::PathBuf;
use std::rc::Rc;

use patina::disk::RealDisk;
use patina::driver::{FixedHost, Session};
use review_driver_support::backend;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The base library checkout (`PATINA_MANIFOLD_BASE`, or the `base/` link), whose
/// packs a test mod on base is built with (ladder-on-base); this test fails without
/// one, as without an engine.
fn base_checkout() -> PathBuf {
    let dir = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    assert!(
        dir.join("base-logic/mod.toml").is_file(),
        "no base library at {}: link a manifold-base checkout there or set PATINA_MANIFOLD_BASE",
        dir.display()
    );
    dir
}

/// The folders `with` names: a test mod, or a base pack (from the base checkout) with
/// every pack it requires before it.
fn with_dirs(with: &[&str]) -> Vec<PathBuf> {
    fn visit(base: &std::path::Path, name: &str, out: &mut Vec<PathBuf>) {
        let dir = base.join(name);
        if out.contains(&dir) {
            return;
        }
        let toml = std::fs::read_to_string(dir.join("mod.toml"))
            .unwrap_or_else(|e| panic!("no base pack `{name}`: {e}"));
        let mut in_deps = false;
        for line in toml.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.starts_with('[') {
                in_deps = line == "[deps]";
                continue;
            }
            if let Some((key, value)) = line.split_once('=').filter(|_| in_deps)
                && !(value.contains("optional") && value.contains("true"))
            {
                visit(base, key.trim().trim_matches('"'), out);
            }
        }
        out.push(dir);
    }
    let mods = root().join("tests/mods");
    let mut out = Vec::new();
    for w in with {
        if w.starts_with("base-") && !mods.join(w).is_dir() {
            visit(&base_checkout(), w, &mut out);
        } else {
            out.push(mods.join(w));
        }
    }
    out
}

/// Test mod `name`, built with the folders of `with`: its component's bytes and
/// its shipped bytes.
fn built(
    backend: &std::sync::Arc<patina_manifold::Backend>,
    name: &str,
    with: &[&str],
) -> (usize, usize) {
    let mods = root().join("tests/mods");
    let with = with_dirs(with);
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(backend)));
    let mut s = Session::open(Rc::new(RealDisk), host, &mods.join(name), &with)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let out = s
        .build(false, false)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(out.built, "{name}: {:#?}", out.diagnostics);
    let component = out.component.expect("a component");
    let shipped = patina_manifold::ship::without_names(&component).expect("it reads back");
    // The payload shapes its declarations claim (v16, D07), to explain a pin that
    // moves with them: each costs 39 bytes and its id's length.
    let claims: Vec<&str> = backend
        .bundle
        .schemas
        .payloads
        .iter()
        .filter(|(_, d)| {
            d.hash
                .as_ref()
                .is_some_and(|h| component.windows(h.len()).any(|w| w == h.as_bytes()))
        })
        .map(|(id, _)| id.as_str())
        .collect();
    eprintln!("claims: {name}: {}", claims.join(", "));
    (component.len(), shipped.len())
}

/// The mods, each with what it depends on.
const MODS: [(&str, &[&str]); 8] = [
    ("patina-nova", &["base-standins", "base-logic"]),
    ("patina-belt", &["base-standins", "base-logic"]),
    (
        "patina-grapple",
        &["base-standins", "base-logic", "base-player"],
    ),
    (
        "patina-towers",
        &["test-patina", "base-vitals", "base-logic", "base-items"],
    ),
    ("patina-coin", &["test-patina"]),
    ("patina-auction", &["test-patina", "base-items"]),
    ("patina-crops", &[]),
    ("patina-beltworks", &["base-standins", "base-logic"]),
];

#[test]
fn mods_without_creatures_are_what_main_builds() {
    let Some(backend) = backend() else { return };
    let got: Vec<(&str, (usize, usize))> = MODS
        .iter()
        .map(|(name, with)| (*name, built(&backend, name, with)))
        .collect();
    for (name, (component, shipped)) in &got {
        eprintln!("bytes: {name}: {component} ({shipped} shipped)");
    }
    let (gated, pinned): (Vec<_>, Vec<_>) = got
        .into_iter()
        .partition(|(name, _)| GATED.iter().any(|(g, _)| g == name));
    assert_eq!(pinned, MAIN);
    assert_eq!(gated.len(), GATED.len());
    for (name, (component, shipped)) in gated {
        let (_, (most, most_shipped)) = GATED.iter().find(|(g, _)| *g == name).unwrap();
        assert!(
            component <= *most && shipped <= *most_shipped,
            "{name}: {component} ({shipped} shipped), over its gate of {most} ({most_shipped})"
        );
    }
}

/// What each builds against the same engine: what `main` (`be904c2`) built, less
/// what the decoder fix of rung 13 (`05d12b8`: a mod walks only the host events it
/// declares) took off every mod that hears one, then E13's direct player lookups
/// (engine `07155eef37`, feature `player_lookup`): nova and belt 31 bytes less (39
/// shipped), coin 16 (24), towers 285 more (104 shipped) and auction 38 (7), since
/// a mod using two lookups now imports two functions where one `players` served
/// both, the trade for lookups constant in the players connected; grapple, crops
/// and beltworks use none. A pin only ratchets down; the two that grew were re-set
/// by the orchestrator, 2026-11-17. Main's: nova 41,081 / 31,691, belt 31,034 /
/// 23,478, grapple 29,408 / 22,151, towers 76,908 / 63,425, coin 36,685 / 27,979,
/// auction 57,767 / 47,050, crops 39,932 / 31,955, beltworks 38,000 / 29,355.
/// From rung 15 a mod that declares no system exports no `plugin-systems`: the
/// grapple, which declares none, 1,026 bytes less (667 shipped; 29,408 / 22,151
/// before), re-pinned downward by the orchestrator, 2026-11-18; the others declare
/// systems and are byte for byte.
/// From engine `8593242cec` (D07) the declarations are v16: they end with the
/// payload shapes a mod was built against, which a mod that claims none writes as
/// an empty list, one byte (each mod one more, component and shipped, than the
/// pins before it). Re-pinned by the batch integration, 2026-11-19.
/// N06 (2026-11-19): each mod's declarations claim the payload shapes its code
/// encodes or decodes, 39 bytes and the payload id's length each: the nova
/// `host-events` (50 more); the belt `due-tasks`, `host-events`, `task-pause`,
/// `task-spawn` (196); the grapple `trace-hits`, `trace-spec` (98); the towers
/// `due-tasks`, `entity-batch-results`, `entity-op`, `host-events`, `task-pause`,
/// `task-spawn` (303); the coin `entity-batch-results`, `entity-op`, `host-events`
/// (157, and 158 shipped: one length there takes a byte more); the auction
/// `guest-into`, `host-events`, `slot-ref` (146); the crops `host-events`,
/// `item-patch`, `kind-settings` (151); beltworks `block-task-spawn`,
/// `due-block-tasks`, `due-tasks`, `host-events`, `task-pause`, `task-spawn` (305).
/// Re-pinned by the batch integration from the test's own output.
/// From perf-opt-1 (2026-11-19) the optimiser (`patina_ir::opt`) folds each lowered
/// body: checks on constants, copies read through, unread sets and loads gone. Every
/// mod is smaller by what its code held of those, the same in both forms: nova 41,
/// belt 24, grapple 171, towers 434, coin 30, auction 1,272 (its maps' row reads),
/// crops 408, beltworks 44 (37,146 / 28,006, 27,098 / 19,792, 28,382 / 21,484,
/// 73,265 / 59,868, 32,765 / 24,308, 53,984 / 43,472, 37,190 / 29,330, 34,299 /
/// 25,886 before). Then (fix 3) an int operation with a constant operand checks
/// only what can overflow, and `div` and `%` by a power of two are a shift and a
/// mask: nova 20 less, belt 8, grapple 4, towers 90, auction 216, crops 59,
/// beltworks 4, coin the same (37,105 / 27,965, 27,074 / 19,768, 28,211 / 21,313,
/// 72,831 / 59,434, 52,712 / 42,200, 36,782 / 28,922, 34,255 / 25,842 before).
/// Then (fix 2) a map of 8 rows or more is found through an index: the auction,
/// the one of these with a map, carries the index of int keys (`patina.map.index`
/// and the probe in `find`), 722 bytes more, 703 shipped (52,496 / 41,984 before).
/// Then (fix 4) a source function of at most 12 instructions, with no loop and no
/// call of another, is inlined where the mod's source calls it, its copy standing
/// where the call and its arguments stood: nova 37 bytes more, coin 33, auction 33
/// (a small function called in more than one place), grapple 3 less (37,085 /
/// 27,945, 32,735 / 24,278, 53,218 / 42,687, 28,207 / 21,309 before). Then an
/// inlined body leaves no `br 0` behind it, an `eqz` of a comparison is the
/// opposite comparison, and a small map's lookup is its look through behind one
/// test: nova 9 less, grapple 9, auction 55 (37,122 / 27,982, 28,204 / 21,306,
/// 53,251 / 42,720 before). Then a map read empty from its part makes no rows:
/// the auction's decoders carry that test, 56 bytes more (53,196 / 42,665 before).
/// Batch B (2026-11-19) merged perf-opt-1, measured against engine `d3bc73a70b`,
/// onto batch A's pins against `ef041bfd4f`: each mod is perf-opt-1's figure plus
/// D07's byte and its N06 claims above, to the byte (nothing else moved). Re-pinned
/// by the batch integration from the test's own output.
/// defects-c (2026-11-19), measured on main `4257683`: every mod's allocator says
/// why it failed, and `cabi_realloc` keeps its own that only traps (D61), 196 bytes
/// (174 shipped), the crops' whole change. The rest is a reading the engine refuses
/// failing the run in its words (D50) and, in mods with paused calls, their wait
/// sites naming their function (D54): nova 246, belt 384, grapple 274, towers 593,
/// coin 231, auction 917, beltworks 251 (the pins before these are batch B's above).
/// Then D09: the shape a component carries gives each part's persist version (its
/// format 2), two bytes a part where the mod's ledger has the shape, and a mod with no
/// ledger (the towers, the auction) declares every part a draft of 1, which the
/// shape marks and the declarations list (the engine's E1): nova 20, belt 12,
/// grapple 14, towers 440, coin 12, auction 142, crops and beltworks none, the same
/// shipped (37,606 / 28,419, 27,843 / 20,489, 28,764 / 21,819, 73,834 / 60,363,
/// 33,353 / 24,850, 54,512 / 43,881 before).
/// Batch D (2026-11-20, engine bulk-5 `49143d361c`): lang-core-2's fix of a string
/// kept across a wait (`f33164b`, read back whole) makes the towers 26 bytes fewer
/// (74,274 / 60,803 before); every other mod is byte for byte as it was.
/// blocks-1 (2026-11-20, engine `7dca445032`): each cell of a block timer's or
/// catch-up's record runs in a nested run of its own, marked with `handled-parts`
/// (the engine's D06), so a failed cell is undone alone: the crops, the one of these
/// with a block timer, 273 bytes more (196 shipped; 37,344 / 29,385 alone). Then
/// the crops took two test-only blocks for the e2e (`watcher.pta`, `breaker.pta`),
/// 9,859 more (9,096 shipped). Every other mod is byte for byte as it was (37,071 /
/// 29,189 before). Batch F took the growth and gates the crops (`GATED`). Then
/// items-screens-1 said a dropped request in the mod's log (I3): the auction, the one
/// of these with a request, 177 bytes more (177 shipped; 54,654 / 44,023 before).
/// base-lib-1 (2026-11-20, K1): a trait's key names the namespace its mod keys
/// things in, so `base-standins` (`namespace = "base"`)'s trait is
/// `base::Freezable`, not `base-standins::Freezable`: 9 bytes fewer for each copy
/// of the key a mod's component holds (a section's length may lose a byte too). The
/// nova 17 fewer, the belt 18, the beltworks 9
/// (37,626 / 28,439, 27,855 / 20,501, 35,004 / 26,544 before); every other mod is
/// byte for byte as it was.
/// perf/cost-items (2026-11-21, engine `cf51a64ea5`), each cost item alone:
/// - C05, an asset setting kept as its id until code reads it: the towers 167 more
///   (108 shipped) and the coin 72 (44), the mods with an asset setting (a resolver a
///   form read, its check at each read, and the decoder keeping the id; less the key
///   glue's allocation, now the module's answer area);
/// - C04, the write-back's compare eight bytes at a time, then four: 83 in every mod,
///   the same shipped.
///
/// C07 (client runs), C06 (kept data) and C08 (a negative loop item) move none of
/// these (37,609 / 28,422, 27,837 / 20,483, 28,778 / 21,833, 74,248 / 60,777, 33,365 /
/// 24,862, 54,831 / 44,200, 34,995 / 26,535 before).
///
/// screens-text-1 I2 (2026-11-21, engine `cf51a64ea5`): a text is the engine's
/// message, a key and its arguments, translated on each reader's machine (C11). A
/// literal is its key, shorter than most words, and text made of values carries the
/// code that writes its arguments: the coin 63 shipped bytes fewer, the towers 2
/// fewer (19 more in full), the auction 137 more (its prices and names are
/// arguments). Re-set from 74,248 / 60,777, 33,365 / 24,862 and 54,831 / 44,200.
///
/// Batch M (2026-11-21) joins the two, each as measured above: the cost items' then the
/// text's. Then engine bulk-16 (`e4bd64faca`): the declarations end with `item_scopes`
/// (an item component's handler scopes, added to v16 in place), which a mod with none
/// writes as an empty list: one byte each, the same shipped.
///
/// base-lib-4 (2026-11-20, K2c), merged into ladder-on-base: a `pub fn` of an `extend` on an entity's type is
/// a free function other mods call, declared and exported: the grapple's `extend
/// Motions { pub fn pull }`, 481 bytes more (454 shipped; 28,778 / 21,833 before).
/// Every other mod is byte for byte as it was. Then its motion's step reads the
/// body's gravity (E1): 38 bytes more (38 shipped; 29,259 / 22,287 before). Joined to
/// batch M's, the grapple is 29,322 / 22,350 as measured (not the sum predicted at the
/// merge, 29,381 / 22,409).
///
/// ladder-on-base (2026-11-21, base `c9419a7`): the freeze spell's mods build on the
/// base library's base-logic, not the stand-ins. The nova's recharge is base-logic's
/// `Cooldown`, called across mods: its own copy's code is gone, 1,543 bytes fewer (984
/// shipped). The belt and the conveyor block, built against base-logic's surface for
/// `Freezable` instead of the stand-ins', are 24 bytes more each (24 shipped; 27,921 /
/// 20,567 and 35,079 / 26,619 before; measured, not traced to the byte).
///
/// crossmod engine-backed (2026-11-21), merged after ladder-on-base: the belt's conveyor offers `Freezable`, a
/// `pub` trait, and its `emit thawed` raises the trait's event too (the engine's E1),
/// for mods that offer the trait without depending on the belt: `raise-trait`'s import
/// and the function that calls it, 718 bytes, 520 shipped. Re-set from 27,921 / 20,567.
/// Both, as measured on the merge: the belt is main's with ladder-on-base's 24 bytes.
///
/// ladder-on-base, 08 (2026-11-21): the grapple builds on base-logic's Cooldown and
/// base-player's Pull and `motion.pull`, called across mods: its own copies' code is
/// gone, 3,753 bytes fewer (3,002 shipped; 29,322 / 22,350 before).
///
/// ladder-on-base, 05 (2026-11-21): the auction house builds on base-items' CoinPurse and
/// Mail, its items mailed through `Mail.send_item` (an item stack in a call between mods,
/// C1): its own purse's and mail's code is gone, 9,127 bytes fewer (8,757 shipped;
/// 55,092 / 44,421 before).
///
/// base-lib-4 (2026-11-21, K2c): a `pub fn` of an `extend` on an entity's type is a
/// free function other mods call, declared and exported: the grapple's `extend
/// Motions { pub fn pull }`, 481 bytes more (454 shipped); then its motion's step
/// reads the body's gravity (E1), 38 more (38 shipped). Every other mod is byte for
/// byte as it was (28,862 / 21,917 before).
///
/// Engine bulk-17 (`9d6c963cf2`, the wide handler mask, declarations v17): a handler's
/// entity kinds sit from bit 64, not 32 (`host_kinds_wide`), so a handler mask holding an
/// entity kind is 32 bits longer as a varint, 4 or 5 bytes by where its highest bit
/// falls: the towers 5, the coin 4, the same shipped (74,518 / 60,967 and 33,458 / 24,927
/// before); the other mods' masks hold host kinds only and are as they were.
///
/// ladder-on-base, 04's test mod (2026-11-21): the towers build on base-vitals' Health,
/// base-logic's Button and base-items' CoinPurse, called across mods: their own copies'
/// code is gone, 4,463 bytes fewer (3,958 shipped; 74,523 / 60,972 before).
///
/// Engine bulk-18 (`f557c79df4`, declarations v18) in batch Q: a function's declaration
/// carries `callers` (`internal fn`), none for a `pub fn`, one byte per declared
/// function: the nova 5, the belt 4, the grapple 3, the beltworks 2, the same shipped
/// (36,150 / 27,522, 28,663 / 21,111, 25,569 / 19,348 and 35,103 / 26,643 before, as
/// ladder-on-base and batch P's compiler build them together on base `4181a5c`); the
/// towers, the coin and the auction declare no function and are as they were.
///
/// ladder-on-base, the cross-mod fuel (2026-11-22): in a mod none of whose
/// components offers a trait, the guard around a dependency's function never asks
/// for the frames, a constant (6 bytes fewer for the grapple and the towers, 8 for
/// the auction; 25,572 / 19,351, 70,060 / 57,014 and 45,965 / 35,664 before).
///
/// D01 (defects-j, 2026-11-22), on an engine that refuses a tick's limits as
/// `other("tick-limit")` (`tick_limit_refused`): a search asks for one past 4,096 and a
/// `too-large` fails it in longer words ("more than 4,096 things found, or an area
/// reaching past 256 m"), the nova 45 bytes (36,155 / 27,527 before); the towers 120
/// (70,054 / 57,008 before): those words, and their timers' searches test a tick's
/// limit as the code `tick-limit` (its text and a compare of it) where they tested the
/// `too-large` case. The same shipped.
///
/// Engine bulk-20 (batch U; each one byte fewer before): the declarations end with
/// `component_catch_ups` (catchup-countdown E-C1), an empty list for a mod with none:
/// one byte each, the same shipped.
///
/// m3-waiting-calls (editor-r16, batch U; 70,175 / 57,129 before): the towers 15 bytes
/// fewer, the same shipped, measured at its merge (26306e9 -> 6bf4050) against bulk-20
/// and batch U's base; a shrink, taken as measured.
///
/// base-logic 0.3.0 (perf-opt-1, batch W; the owner's item 683): `Freezable` gains a
/// required `thaw() acts`, so each offerer has one more offered function, exported and
/// declared: the nova's puddle 400 bytes more (361 shipped; 36,201 / 27,573 before);
/// the belt's conveyor and crate 673 (593; 28,668 / 21,116), the conveyor's `thaw_in`
/// now calling `thaw`; beltworks' conveyor block 415 (366; 35,106 / 26,646). Every
/// other mod is byte for byte as it was. Measured on bulk-21 `ff15deb6ab`.
///
/// A2 (2026-11-30): a screen's `int` may come as a whole `F32`, and the request decoder
/// takes it: the auction, whose requests take ints, 96 bytes more (96 shipped;
/// 45,958 / 35,657 before). Every other mod is byte for byte as it was.
///
/// P5 (night/traces `acbab745`, 2026-12-01): `aim.trace`'s hit decodes its normal and
/// block and is seven values wider, and the call takes the trace's shape: the grapple,
/// which traces, 296 bytes more (296 shipped; 25,567 / 19,346 before). Every other mod is
/// byte for byte as it was. Measured in the night's final run against engine `a925bc5826`.
///
/// The gaps round (2026-12-04, `gaps/all` at `51150629`, engine `combined/patina-tonight`,
/// base `base-combined-r2`): this test failed through the round for the pins below, and
/// its re-pin was left to r4/lang-small, which measured it unchanged by its own work
/// (2026-12-05). The patina-db pins measuring the same changes were re-pinned as each
/// landed: O8's reach, where `world` is the world the code's entity is in
/// (`world-spaces`, `space-of`; `tower_costs`, `rung10_bytes`, `freeze_backend`'s nova
/// 125 / 101), X3 and X5's wide things (the nova's census, 2,047 / 1,670, and its
/// entity found again by its lasting id, 311 / 212), a trait's raise taking its values'
/// bytes (the belt 10), and the rest of the round's language and engine work, not
/// attributed here byte by byte. None is a creature's: no mod here imports
/// a brain call, a hook or a creature's glue (the grapple's `make-noise` is its own
/// `make_noise`, since rung 7). Measured from the test's own output: nova 2,729 bytes
/// more (2,094 shipped; 36,601 / 27,934 before), belt 10 (10; 29,341 / 21,709), grapple
/// 131 (131; 25,863 / 19,642), towers 975 (766; 70,160 / 57,114), coin 234 (234; 33,463 /
/// 24,932), auction 859 (652; 46,054 / 35,753), beltworks 7 (7; 35,521 / 27,012).
///
/// r5/engine-fixes (2026-12-05): a setting pointing at a placed thing is the engine's
/// entity reference (a handle, then the lasting id, decoded), and a read of one that is
/// unset, or whose thing is gone, fails the run naming it: the towers, whose waves
/// read a marker, a road and a lever, 370 bytes more (370 shipped; 71,135 / 57,880
/// before). Every other mod is byte for byte as it was.
///
/// r7/proofs-4 (2026-12-05): a take from a player with no reachable bag says "this mod"
/// where it said "the auction house", for any mod: the auction 9 bytes fewer (9
/// shipped; 46,913 / 36,405 before). Every other mod is byte for byte as it was.
///
/// r8/quests (Q37, 2026-12-05): a call to a dependency's component asks first whether
/// the entity carries it, and fails the run in the engine's words when it doesn't (the
/// engine refuses one only once the run has read the component): nova 229 bytes more
/// (208 shipped), grapple 230 (208), towers 181 (181), auction 395 (354), the mods that
/// call another mod's component. Every other mod is byte for byte as it was.
///
/// r8/run-actor (2026-12-05, engine `r8/run-actor-engine`): a run's player is a
/// press's, a touch's and a gift's as well as a use's (Q35), and follows a call into
/// another mod, whose callable entries take the player carried to them (Q34), so a mod
/// with those handlers or entries finds the player's body (`player-of`) and carries it
/// (`carry-player`, `run-player`). By what each mod has, not measured apart: the nova
/// (presses) 1,283 bytes more (980 shipped; 39,330 / 30,028 before), the grapple
/// (predicted presses) 1,683 (1,193; 25,994 / 19,773), the towers (uses, `pub fn`s)
/// 992 (889; 71,505 / 58,250), the coin (a touch, `pub fn`s) 147 (147; 33,697 /
/// 25,166), the auction (a `pub fn`) 422 (319; 46,904 / 36,396). No compiler change
/// came between r7/proofs-4's pin and this one. The belt and the beltworks are byte
/// for byte as they were.
///
/// The r8 integration (2026-12-05): r8/quests and r8/run-actor merged (r8/lang,
/// r8/motions-items and r8/harness change none of these mods). Each mod's growth is the
/// sum of the two above, byte for byte, but for the grapple's source, one byte under
/// the sum (27,906, not 27,907; not traced: the two changes' source bytes are not
/// strictly additive); shipped, the sum exactly (21,174).
///
/// r9/answers (R8-4, owner 2026-12-05): the engine refuses a call to a component the
/// entity lacks whether or not the run read it, so r8/quests' has-check before the call
/// is gone, and each mod that calls another mod's component is that check's bytes
/// smaller: nova 229 bytes fewer (208 shipped; 40,842 / 31,216 before), grapple 229
/// (208; 27,906 / 21,174: the source r8/run-actor's alone, so the integration's byte
/// under the sum was the check's), towers 181 (181; 72,678 / 59,320), auction 395 (354;
/// 47,721 / 37,069). The belt, the coin and the beltworks are byte for byte as they were.
///
/// r9/calls (2026-12-05): a call of the mod's own component on another entity
/// (`player.CoinPurse.earn`) is no call into another mod, so a mod that makes no other
/// keeps no player for one: the coin, which calls only its own components, 147 bytes
/// fewer (147 shipped), r8/run-actor's growth undone, back to 33,697 / 25,166. Every
/// other mod calls another mod and is byte for byte as it was.
///
/// The r9 integration (2026-12-05): both merged; each mod's change is one unit's alone
/// (the coin r9/calls', the rest r9/answers'), measured.
const MAIN: [(&str, (usize, usize)); 7] = [
    ("patina-nova", (40_613, 31_008)),
    ("patina-belt", (29_351, 21_719)),
    ("patina-grapple", (27_677, 20_966)),
    ("patina-towers", (72_497, 59_139)),
    ("patina-coin", (33_697, 25_166)),
    ("patina-auction", (47_326, 36_715)),
    ("patina-beltworks", (35_528, 27_019)),
];

/// The mods gated rather than pinned: at most these bytes (component, shipped). Batch
/// F (2026-11-20, engine `7dca445032`) took the crops' growth from blocks-1 (each cell
/// of a block timer's or catch-up's record run alone, 273 bytes, 196 shipped; and the
/// e2e's two test-only blocks) and gates the crops at what it measured, 47,203 /
/// 38,481, plus 10%: its test-only blocks move with the blocks work to come, while
/// the mods above stay pinned to the byte. blocks-1b (2026-11-20, engine merge-bulk
/// `654aa0764a`) grew the crops past that gate, to 57,584 / 47,385 (+10,381 / +8,904
/// shipped):
/// - its nightbloom's `~grow_time` follows the setting (E5, `MemorylessIn`);
/// - the e2e's three test-only blocks: the tally (ticks, E4), the piñata (`Loot.roll`,
///   E2) and the keeper with its needed `Counter` (E3b).
///
/// The gate is that, plus 10%; its re-set is the orchestrator's. world-fill
/// (2026-11-20, engine merge-bulk `39fc9853c4`) grew the crops to 73,947 / 61,700
/// (+16,363 / +14,315 shipped): its test-only mason waits for a fill, which brings
/// the task runtime, the event waits and the fill's glue into a mod that had none.
/// The gate is that, plus 10%; its re-set is the orchestrator's. The gaps round
/// (2026-12-04) grew the crops to 109,213 / 92,158 (+35,266 / +30,458 shipped over
/// world-fill's measure): its test-only blocks hold a container and keep coins and
/// maps of items in their cells (B3), read what they kept in `on broken` (B3), and its
/// mason fills spheres and columns, undoably, and replaces and reverts (TIER-2 A6). The
/// gate is that, plus 10%, re-set by r4/lang-small on the orchestrator's brief
/// (2026-12-05).
const GATED: [(&str, (usize, usize)); 1] = [("patina-crops", (120_134, 101_373))];
