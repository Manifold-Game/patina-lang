//! A case the parity gate can't compare (decisions, "Input and prediction": how rung 15
//! brought Patina mods to the browser): it fails the publish, and
//! `--allow-uncompared` ships it anyway, the receipt saying so. The grapple of
//! `publish.rs` (its predicted press pulls through base-player's `motion.pull`, a call
//! to another mod), published by the driver with the engine's own packer in-process,
//! but its gate's stage not given base-player: the case's call to it is one the stage
//! can't answer as a player's machine would.
//!
//! - `a_case_the_gate_cant_compare_fails_the_publish`: without the allowance the packer
//!   refuses, naming the case and what it reached, and nothing is published; with it the
//!   `.mod` is written and its receipt records the allowance and the case.

mod publish_support;
mod support;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use cargo_mod::publish::{PublishInput, Published, publish_component};
use patina::publish::Packer;
use publish_support::{EXAMPLES, deps_of};
use support::{Session, copy_sources, repo};

/// The engine's packer, in-process, its gate's stage given the session's dependency
/// folders but base-player's.
struct Packing {
    allow_uncompared: bool,
    published: RefCell<Option<Published>>,
}

impl Packer for Packing {
    fn sdk(&self) -> Result<String, String> {
        Ok(cargo_mod::sdk::SDK_VERSION.to_string())
    }

    fn publish(
        &self,
        manifest: &Path,
        component: &Path,
        deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>> {
        let staged: Vec<PathBuf> = deps
            .iter()
            .filter(|d| !d.ends_with("base-player"))
            .cloned()
            .collect();
        assert_eq!(
            staged.len() + 1,
            deps.len(),
            "base-player left out: {deps:?}"
        );
        let published = publish_component(&PublishInput {
            manifest,
            component,
            out: None,
            provenance: None,
            assets_validated: false,
            allow_uncompared: self.allow_uncompared,
            deps: &staged,
        })
        .map_err(|e| {
            format!("{e:#}")
                .lines()
                .map(String::from)
                .collect::<Vec<_>>()
        })?;
        self.published.replace(Some(published));
        Ok(vec!["cargo-mod: published".into()])
    }

    fn name(&self) -> String {
        "cargo_mod::publish::publish_component".to_string()
    }
}

/// Publish the grapple from a copy under `root`: the driver's publication and what the
/// packer published, if it did.
fn publish(
    root: &Path,
    allow_uncompared: bool,
) -> (patina::driver::Publication, Option<Published>) {
    let grapple = EXAMPLES.iter().find(|e| e.id == "patina-grapple").unwrap();
    let dir = root.join(grapple.id);
    copy_sources(grapple.id, &dir);
    for extra in grapple.extra {
        let from = repo().join(extra);
        std::fs::copy(&from, dir.join("scripts").join(from.file_name().unwrap())).unwrap();
    }
    let mut session = Session::open(&dir, &deps_of(grapple));
    let packer = Packing {
        allow_uncompared,
        published: RefCell::new(None),
    };
    let p = session.driver.publish(&packer).expect("the packer runs");
    for line in &p.packer {
        eprintln!("{line}");
    }
    (p, packer.published.take())
}

#[test]
fn a_case_the_gate_cant_compare_fails_the_publish() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let (p, published) = publish(&tmp.path().join("refused"), false);
    let said = p.packer.join("\n");
    assert!(published.is_none(), "nothing published: {}", p.summary);
    assert_eq!(p.archive, None, "{}", p.summary);
    assert!(
        said.contains("parity NOT COMPARED") && said.contains("--allow-uncompared"),
        "the packer says what it could not compare and how to ship anyway: {said}"
    );
    assert!(
        said.contains("base-player"),
        "it names what the stage lacked: {said}"
    );
    assert!(
        !tmp.path()
            .join("refused/patina-grapple/patina-grapple.mod")
            .exists(),
        "no .mod"
    );

    let (p, published) = publish(&tmp.path().join("allowed"), true);
    let published = published.unwrap_or_else(|| panic!("shipped anyway: {:#?}", p.packer));
    assert!(p.archive.is_some(), "{}", p.summary);
    let r = &published.receipt;
    assert!(r.uncompared_allowed, "the receipt records the allowance");
    assert!(
        !r.unmodeled.is_empty() && r.unmodeled.iter().any(|c| c.contains("base-player")),
        "and the case: {:?}",
        r.unmodeled
    );
    eprintln!("not compared: {:#?}", r.unmodeled);
}
