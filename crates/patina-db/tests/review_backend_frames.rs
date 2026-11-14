//! Calls on other entities and the frames a run holds (review finding BK9 = IR-F3):
//! a frame is a copy of an entity's parts, and a call chain that comes back to an
//! entity the run already holds must see its changes and lose none. Run against a
//! scripted host. Fails without an engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const A: (u64, u64) = (11, 110);
const B: (u64, u64) = (22, 220);

fn duel(score: i64, hits: i64) -> Vec<u8> {
    Bytes::default().int(score).int(hits).done()
}

fn two_duellists() -> Scripted {
    let mut h = Scripted::new();
    for e in [A.0, B.0] {
        h.parts.insert((e, part("duel")), vec![]);
        h.parts.insert((e, part("duel--public")), duel(0, 0));
    }
    h
}

/// BK9: A's handler changes `score`, calls B, and B calls back into A. The call
/// back read A's part from the host (stale: A's change was only in its frame), and
/// when the handler ended its frame overwrote what the call back wrote.
#[test]
fn bk9_a_call_chain_that_comes_back_loses_nothing() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "duel.pta",
            "component Duel {
    sync var score = 0
    sync var hits = 0

    pub fn reward() {
        score += 1
    }

    pub fn strike(by: Entity with Duel) {
        hits += 1
        by.Duel.reward()
    }

    on touch(other: Entity with Duel) {
        score += 10
        other.Duel.strike(entity)
        // What the call back added is there to read.
        if score == 11 { score += 100 }
    }
}
",
        )],
    ));
    let mut run = Run::new(&linked, two_duellists());
    run.dispatch("Duel", "touch", A, B).unwrap();
    assert_eq!(
        run.host().parts[&(A.0, part("duel--public"))],
        duel(111, 0),
        "A: its own +10, the call back's +1, and it read both"
    );
    assert_eq!(run.host().parts[&(B.0, part("duel--public"))], duel(0, 1));
}

/// The same through a call on the run's own entity, reached as an `Entity` value.
#[test]
fn bk9_a_call_on_the_runs_own_entity_through_a_value_shares_its_state() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "duel.pta",
            "component Duel {
    sync var score = 0
    sync var hits = 0

    pub fn reward() {
        score *= 2
    }

    fn again(who: Entity with Duel) {
        who.Duel.reward()
    }

    on touch(other: Entity with Duel) {
        score += 10
        again(entity)
        score += 1
    }
}
",
        )],
    ));
    let mut run = Run::new(&linked, two_duellists());
    run.dispatch("Duel", "touch", A, B).unwrap();
    assert_eq!(
        run.host().parts[&(A.0, part("duel--public"))],
        duel(21, 0),
        "(0 + 10) doubled, then + 1"
    );
}

/// A call on another entity that fails after it came back to the caller's entity
/// leaves both as they were before the call: the engine's journal undoes it, and
/// the caller's frame agrees with the journal afterwards.
#[test]
fn bk9_a_failed_call_that_came_back_leaves_no_trace() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "duel.pta",
            "enum Oops { no }

component Duel {
    sync var score = 0
    sync var hits = 0

    pub fn reward() {
        score += 1
    }

    pub fn strike(by: Entity with Duel) -> int fails Oops {
        hits += 1
        by.Duel.reward()
        fail .no
    }

    on touch(other: Entity with Duel) {
        score += 10
        let got = match other.Duel.strike(entity) {
            v: int => v
            .no => 100
        }
        score += got
    }
}
",
        )],
    ));
    let mut run = Run::new(&linked, two_duellists());
    run.dispatch("Duel", "touch", A, B).unwrap();
    assert_eq!(
        run.host().parts[&(A.0, part("duel--public"))],
        duel(110, 0),
        "the call back's +1 is undone with the call"
    );
    assert_eq!(run.host().parts[&(B.0, part("duel--public"))], duel(0, 0));
}

// ---- a predicted run's server-only parts (second engine wave, eng-fixes "Noticed" 4)

const VAULT: &str = "component Vault {
    sync var casts = 0
    var stash = 0

    predicted on press(@game:cast) {
        casts += 1
        server { stash += 5 }
        casts += 1
        server { stash += 1 }
    }
}
";

const BODY: u64 = 7;
const READ_PART: &str =
    "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-entity-component";
const WRITE_PART: &str =
    "manifold:ecs/resource-bundle#[method]resource-bundle-handle.write-entity-component";
const INSERT_PART: &str =
    "manifold:ecs/resource-bundle#[method]resource-bundle-handle.insert-entity-component";

/// The server's host for [`VAULT`] on [`BODY`], its `stash` at 7. With `unsent`,
/// the engine hands a predicted run the part the presser is not sent (the plain
/// vars) only inside `server { }`, as it will once it stops staging such parts
/// outside a block; without, it stages them for the whole run, as it does today.
fn vault_host(unsent: bool) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((BODY, part("vault")), Bytes::default().int(7).done());
    h.parts.insert(
        (BODY, part("vault--public")),
        Bytes::default().int(0).done(),
    );
    if unsent {
        h.unsent.insert(part("vault"));
    }
    // `ref-of`: ok(some({ entity, id })).
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, 70);
        Ok(vec![])
    });
    h
}

/// A predicted run's frames are decoded when it starts, outside any block. The
/// part of plain vars is the server's alone, so the run takes it again when its
/// outermost `server { }` opens and writes it back when that block closes: a
/// plain var read and changed in a block reads what the entity holds and sticks,
/// whether or not the engine stages the part outside the block. Both blocks of the
/// handler see the stash, and the second sees the first's change.
#[test]
fn a_server_block_takes_the_plain_vars_when_it_opens_and_writes_them_when_it_closes() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("vault.pta", VAULT)]));
    for unsent in [true, false] {
        let mut run = Run::new(&linked, vault_host(unsent));
        run.predicted("Vault.press@game:cast", BODY, Trigger::Press)
            .unwrap_or_else(|e| panic!("unsent {unsent}: {e:?}"));
        assert_eq!(
            run.host().parts[&(BODY, part("vault"))],
            Bytes::default().int(13).done(),
            "unsent {unsent}: 7, then 5 and 1 more"
        );
        assert_eq!(
            run.host().parts[&(BODY, part("vault--public"))],
            Bytes::default().int(2).done(),
            "unsent {unsent}: the synced var, changed around the blocks, is kept"
        );
        let vault = Val::I64(part("vault") as i64);
        let log = &run.host().log;
        // The part is never added: the entity carries it.
        assert!(
            !log.iter()
                .any(|a| a.name == INSERT_PART && a.args[2] == vault),
            "unsent {unsent}: the plain vars' part was inserted"
        );
        // Each block wrote its change, inside the block.
        let writes: Vec<u32> = log
            .iter()
            .filter(|a| a.name == WRITE_PART && a.args[2] == vault)
            .map(|a| a.depth)
            .collect();
        assert_eq!(writes, [1, 1], "unsent {unsent}: one write a block, in it");
        // And each took the part when it opened.
        let reads_in = log
            .iter()
            .filter(|a| a.name == READ_PART && a.args[2] == vault && a.depth == 1)
            .count();
        assert_eq!(reads_in, 2, "unsent {unsent}");
    }
}

/// The player's machine skips the blocks: it reads the part it does not have once,
/// when the frames open, and never writes it.
#[test]
fn the_pressers_machine_takes_nothing_at_a_block() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("vault.pta", VAULT)]));
    let mut h = vault_host(true);
    h.server = false;
    h.parts.remove(&(BODY, part("vault")));
    let mut run = Run::new(&linked, h);
    run.predicted("Vault.press@game:cast", BODY, Trigger::Press)
        .unwrap();
    let vault = Val::I64(part("vault") as i64);
    let log = &run.host().log;
    assert_eq!(
        log.iter()
            .filter(|a| a.name == READ_PART && a.args[2] == vault)
            .count(),
        1
    );
    assert!(
        !log.iter()
            .any(|a| (a.name == WRITE_PART || a.name == INSERT_PART) && a.args[2] == vault)
    );
    assert_eq!(
        run.host().parts[&(BODY, part("vault--public"))],
        Bytes::default().int(2).done()
    );
}
