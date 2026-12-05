//! Decided rules of predicted presses only two machines show (decision-proofs, unit
//! r7/proofs-3), on the test mod `tests/mods/patina-r7-proofs-3` (`scripts/presses.pta`):
//! each component on the body of a predicting client (`manifold-mod-test`'s
//! `Presser`, its server's answers held back six ticks).
//!
//! - `a_run_failing_only_on_the_pressers_machine_shows_nothing_and_runs_no_defer` (A2,
//!   P2): the caster's count runs out of the predicted part's fuel on the presser's
//!   machine, not on the server; nothing it did shows there, its `defer` included,
//!   until the server's answer, which is the server's run.
//! - `predicted_code_reads_the_pressers_own_body_input` (P2, items-screens-1 E3): a
//!   press read with another key held shows at once on the presser's machine, and the
//!   server agrees.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack};

const MOD_ID: &str = "patina-r7-proofs-3";
const PACK: &str = "patina-e2e-r7-proofs-3";
const LATENCY: u32 = 6;

struct Rig {
    server: Server,
    presser: Presser,
    me: u64,
    _tmp: tempfile::TempDir,
}

/// The mod built, a floor, and a predicting player whose body carries the components
/// `names` (each its marker part and its synced part).
fn rig(names: &[&str]) -> Rig {
    let parts: Vec<String> = names
        .iter()
        .flat_map(|n| [format!("{MOD_ID}:{n}"), format!("{MOD_ID}:{n}--public")])
        .collect();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    Session::open(&dir, &[])
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let players = tmp.path().join(PACK);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    player_pack(&players, PACK, &parts, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let me = support::body_of(&mut server, presser.player_id().unwrap()).expect("its body");
    presser.take_cues();
    Rig {
        server,
        presser,
        me,
        _tmp: tmp,
    }
}

/// The ints of component `name`'s synced part on the presser's body as its own
/// machine shows them.
fn shown(presser: &Presser, name: &str) -> Vec<i64> {
    let key = format!("{MOD_ID}:{name}--public");
    ints(
        &support::presser_part(presser, &key)
            .unwrap_or_else(|| panic!("the presser's machine holds no `{key}`")),
    )
}

/// The ints of component `name`'s synced part on `entity` on the server.
fn held(server: &mut Server, entity: u64, name: &str) -> Vec<i64> {
    ints(&support::part(
        server,
        entity,
        &format!("{MOD_ID}:{name}--public"),
    ))
}

#[test]
fn a_run_failing_only_on_the_pressers_machine_shows_nothing_and_runs_no_defer() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["caster"]);
    support::watch(&mut server, &mut presser, &mut []);
    presser.press("patina-r7-proofs-3:cast").unwrap();
    // casts, spun, cleanups
    assert_eq!(
        shown(&presser, "caster"),
        [0, 0, 0],
        "the presser's run ran out: nothing shown, no defer"
    );
    let local = presser.local_problems();
    eprintln!("presser {local:#?}");
    assert!(!local.is_empty(), "the presser's own run failed");
    support::until_answered(&mut server, &mut presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    let on_server = held(&mut server, me, "caster");
    eprintln!("server {on_server:?}");
    assert_eq!(on_server[..2], [1, 1_000_000], "the server's run kept");
    assert_eq!(
        shown(&presser, "caster"),
        on_server,
        "and the server's answer shown"
    );
    server.shutdown().unwrap();
}

#[test]
fn predicted_code_reads_the_pressers_own_body_input() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["reader"]);
    support::watch(&mut server, &mut presser, &mut []);
    for _ in 0..3 {
        presser.hold(&["patina-r7-proofs-3:aim"]).unwrap();
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
    }
    presser
        .hold(&["patina-r7-proofs-3:aim", "patina-r7-proofs-3:read"])
        .unwrap();
    // reads, aimed
    assert_eq!(
        shown(&presser, "reader"),
        [1, 1],
        "the aim held, read at once on the presser's machine"
    );
    presser.idle();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2)
        .unwrap();
    presser.press("patina-r7-proofs-3:read").unwrap();
    assert_eq!(shown(&presser, "reader"), [2, 1], "read without the aim");
    support::until_answered(&mut server, &mut presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(held(&mut server, me, "reader"), [2, 1], "the server agrees");
    let local = presser.local_problems();
    assert!(local.is_empty(), "{local:#?}");
    server.shutdown().unwrap();
}
