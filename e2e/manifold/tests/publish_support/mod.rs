//! Shared by rung 15's tests (`publish.rs`, `browser_load.rs`): the example mods with
//! predicted or client code, published by `patina publish` with the engine's own
//! packer in-process, E1's library call (`cargo_mod::publish::publish_component`)
//! behind the driver's seam. A module of its own, not `support`'s, so only the tests
//! that publish link the packer.
#![allow(dead_code)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use cargo_mod::publish::{PublishInput, Published, publish_component};
use patina::publish::Packer;

use crate::support::{Session, copy_sources, repo};

/// The engine's packer, in-process: E1's library call.
#[derive(Default)]
pub struct EnginePacker {
    /// Publish though the gate could not compare a case (`--allow-uncompared`).
    pub allow_uncompared: bool,
    pub published: RefCell<Option<Published>>,
}

impl Packer for EnginePacker {
    fn sdk(&self) -> Result<String, String> {
        Ok(cargo_mod::sdk::SDK_VERSION.to_string())
    }

    fn publish(&self, manifest: &Path, component: &Path) -> Result<Vec<String>, Vec<String>> {
        let published = publish_component(&PublishInput {
            manifest,
            component,
            out: None,
            provenance: None,
            assets_validated: false,
            allow_uncompared: self.allow_uncompared,
        })
        .map_err(|e| {
            format!("{e:#}")
                .lines()
                .map(String::from)
                .collect::<Vec<_>>()
        })?;
        let r = &published.receipt;
        let line = format!(
            "cargo-mod: parity PASS — {} cases ({} server, {} client)",
            r.matched_cases, r.server_cases, r.client_cases
        );
        self.published.replace(Some(published));
        Ok(vec![line])
    }

    fn name(&self) -> String {
        "cargo_mod::publish::publish_component".to_string()
    }
}

/// An example mod as its e2e tests build it: the test mod's sources, and `extra`
/// scripts from its example folder.
pub struct Example {
    pub id: &'static str,
    pub extra: &'static [&'static str],
    /// The parity gate's cases (fixture format 4, the engine's E2): server systems,
    /// client systems, predicted handlers, and all it matched (an unknown system a
    /// side among them).
    pub cases: (u32, u32, u32, u32),
    /// The cases its browser half could not compare, each `case: import`.
    pub unmodeled: &'static [&'static str],
    /// Published with them (`--allow-uncompared`), until the engine's E7 lets the
    /// gate compare them: the rung does not close with an allowance.
    pub allow_uncompared: bool,
}

/// The examples with predicted or client code (rung 15's question 7).
pub const EXAMPLES: &[Example] = &[
    Example {
        id: "patina-grapple",
        extra: &["examples/scripts/08-grapple/grapple_rope.pta"],
        // The rope's frame system; three predicted handlers (the grapple's press,
        // the spotter's, the motion's end), of which the end is matched: the two
        // presses trace from the holder's aim, which the browser half doesn't model
        // yet; an unknown system a side.
        cases: (0, 1, 3, 4),
        unmodeled: &[
            "Grapple.on press(@patina-grapple:grapple): manifold:entity/entity#trace",
            "Spotter.on press(@patina-grapple:spot): manifold:entity/entity#trace",
        ],
        allow_uncompared: true,
    },
    Example {
        id: "patina-frost",
        extra: &[],
        // No system; the cast, predicted, matched; an unknown system a side.
        cases: (0, 0, 1, 3),
        unmodeled: &[],
        allow_uncompared: false,
    },
];

pub fn standins() -> PathBuf {
    repo().join("tests/mods/base-standins")
}

/// Publish `example` from a copy of its folder under `root`: the driver's
/// publication, the packer's own account of it, and the folder.
pub fn publish(
    root: &Path,
    example: &Example,
) -> (patina::driver::Publication, Published, PathBuf) {
    let dir = root.join(example.id);
    copy_sources(example.id, &dir);
    for extra in example.extra {
        let from = repo().join(extra);
        std::fs::copy(&from, dir.join("scripts").join(from.file_name().unwrap())).unwrap();
    }
    let mut session = Session::open(&dir, &[standins()]);
    let packer = EnginePacker {
        allow_uncompared: example.allow_uncompared,
        ..EnginePacker::default()
    };
    let started = std::time::Instant::now();
    let p = session.driver.publish(&packer).expect("the packer runs");
    for line in &p.packer {
        eprintln!("{line}");
    }
    assert!(
        p.archive.is_some(),
        "{}: {:#?}",
        p.summary,
        p.build.diagnostics
    );
    let published = packer.published.take().expect("the packer published");
    eprintln!(
        "{}: published in {} ms: the component {} B, the .mod {} B, {} bundle files",
        example.id,
        started.elapsed().as_millis(),
        p.build.component.as_ref().map_or(0, Vec::len),
        published.bytes,
        published.bundle_files
    );
    (p, published, dir)
}
