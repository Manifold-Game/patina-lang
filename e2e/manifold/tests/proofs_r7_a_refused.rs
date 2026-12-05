//! The engine's own check of predicted code (decisions, "Input and prediction"):
//! outside `server { }`, predicted code makes only calls both machines answer, and the
//! engine fails a predicted run that makes a server-only call there. The compiler
//! refuses such a call first (its classes are the engine's, from the host
//! description), so the engine's check is a backstop no build of ours reaches. To
//! reach it, this test builds against a description that says one server-only call is
//! predictable: `entity.play_animation` (`Entity.play`, the engine's
//! `manifold:entity/model-pose#play`, class `server`) read as `route`. The engine, which
//! keeps its own classes, then meets the call outside a block.
//!
//! - `the_engine_fails_a_predicted_run_that_makes_a_server_only_call`: against the
//!   real description the build refuses the call (P0835); against the changed one it
//!   builds, and a press of `stamp` (`stamps += 1`, then the call) fails on the
//!   presser's machine, naming the interface as not predictable outside `server { }`,
//!   and on the server alike: neither keeps the count.

mod proofs_r7_a_rig;
mod support;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use patina::disk::RealDisk;
use patina::driver::Host;
use patina_manifold::Backend;
use proofs_r7_a_rig::{key, rig_built};

/// The stamp: a predicted press whose second line makes a server-only call outside
/// `server { }`.
const STAMP: &str =
    "// Test-only (proofs_r7_a_refused.rs): a server-only call outside `server { }`.
component Stamp {
    sync var stamps = 0

    predicted on press(@patina-r7-proofs-4-a:stamp) {
        stamps += 1
        entity.play_animation(@patina-r7-proofs-4-a:wave)
    }
}
";

/// The animation the stamp names.
const ASSETS: &str = "animation patina-r7-proofs-4-a:wave\n";

/// The engine checkout's host bundle, with `Entity.play`'s predicted class read as
/// `route`.
struct Flipped(PathBuf);

impl Host for Flipped {
    fn stamp(&self) -> u64 {
        1
    }

    fn backend(&self) -> Result<Arc<Backend>, String> {
        let mut bundle = patina_host::HostBundle::read_manifold_checkout(&self.0)?;
        let play = bundle
            .description
            .kinds
            .get_mut("Entity")
            .and_then(|k| k.members.get_mut("play"))
            .ok_or("the engine describes no Entity.play")?;
        assert_eq!(
            play.predicted, "server",
            "the engine's class for Entity.play"
        );
        play.predicted = "route".into();
        Ok(Arc::new(Backend::new(bundle)?))
    }
}

fn flipped(dir: &Path, deps: &[PathBuf]) -> support::Session {
    let mut driver = patina::driver::Session::open(
        Rc::new(RealDisk),
        Rc::new(Flipped(support::repo().join("engine"))),
        dir,
        deps,
    )
    .expect("the mod folder opens");
    driver.db.set_verify(true);
    support::Session {
        dir: dir.to_path_buf(),
        driver,
    }
}

#[test]
fn the_engine_fails_a_predicted_run_that_makes_a_server_only_call() {
    support::home();
    // Against the engine's own description, the compiler refuses the call.
    {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(proofs_r7_a_rig::MOD);
        support::copy_sources(proofs_r7_a_rig::MOD, &dir);
        std::fs::write(dir.join("scripts/stamp.pta"), STAMP).unwrap();
        std::fs::write(dir.join("assets.txt"), ASSETS).unwrap();
        let errors = support::Session::open(&dir, &support::standins_and_base(&[]))
            .build()
            .expect_err("the compiler refuses a server-only call outside server { }");
        assert!(
            errors
                .iter()
                .any(|e| e.contains("P0835") && e.contains("stamp.pta")),
            "{errors:#?}"
        );
    }

    let mut r = rig_built(
        &[("scripts/stamp.pta", STAMP), ("assets.txt", ASSETS)],
        &["stamp"],
        false,
        &[],
        flipped,
    );
    support::watch(&mut r.server, &mut r.presser, &mut []);
    r.step(4);
    r.presser.press(&key("stamp")).unwrap();
    // The presser's machine ran it and the engine failed the run at the call: the
    // count it made first is not shown.
    let here: Vec<String> = r
        .presser
        .local_problems()
        .iter()
        .map(|p| format!("{} {:?}", p.reason, p.kind))
        .collect();
    eprintln!("the presser's machine: {here:#?}");
    assert!(
        here.iter()
            .any(|p| p.contains("not predictable outside server")),
        "the presser's run failed at the server-only call: {here:#?}"
    );
    assert_eq!(support::ints(&r.shown("stamp"))[0], 0, "nothing kept here");
    r.until_answered();
    r.step(2 * proofs_r7_a_rig::LATENCY + 4);
    // And the server's.
    let there = r.notices();
    eprintln!("the server: {there:#?}");
    assert!(
        there
            .iter()
            .any(|p| p.contains("not predictable outside server")),
        "the server's run failed at the server-only call: {there:#?}"
    );
    assert_eq!(support::ints(&r.held("stamp"))[0], 0, "nothing kept there");
    assert_eq!(support::ints(&r.shown("stamp"))[0], 0);
    r.server.shutdown().unwrap();
}
