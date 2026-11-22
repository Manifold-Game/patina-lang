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

/// The engine's packer, in-process: E1's library call. No allowance: every case of
/// the examples is compared (the engine's E7).
#[derive(Default)]
pub struct EnginePacker {
    pub published: RefCell<Option<Published>>,
}

impl Packer for EnginePacker {
    fn sdk(&self) -> Result<String, String> {
        Ok(cargo_mod::sdk::SDK_VERSION.to_string())
    }

    fn publish(
        &self,
        manifest: &Path,
        component: &Path,
        deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>> {
        let published = publish_component(&PublishInput {
            manifest,
            component,
            out: None,
            provenance: None,
            assets_validated: false,
            allow_uncompared: false,
            deps,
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
    /// The base packs it builds on (ladder-on-base), which its build is given with what
    /// they need ([`crate::support::base_packs`]).
    pub base: &'static [&'static str],
    /// The parity gate's cases (the engine's E2, on E7's stage): server systems,
    /// client systems, predicted handlers, and all it matched (an unknown system a
    /// side among them): every case.
    pub cases: (u32, u32, u32, u32),
}

/// The examples with predicted or client code (rung 15's question 7).
pub const EXAMPLES: &[Example] = &[
    Example {
        id: "patina-grapple",
        extra: &["examples/scripts/08-grapple/grapple_rope.pta"],
        // Its recharge and its pull.
        base: &["base-logic", "base-player"],
        // The rope's frame system; three predicted handlers (the grapple's press, the
        // spotter's, the motion's end); an unknown system a side.
        cases: (0, 1, 3, 6),
    },
    Example {
        id: "patina-frost",
        extra: &[],
        // The staff's Cooldown and Effects, and the two effects it applies
        // (base-player's slowness and swiftness).
        base: &["base-logic", "base-vitals", "base-player"],
        // No system; the cast, predicted; an unknown system a side.
        cases: (0, 0, 1, 3),
    },
];

pub fn standins() -> PathBuf {
    repo().join("tests/mods/base-standins")
}

/// What `example` is built and loaded with: the stand-ins' data, and the base packs it
/// builds on with what they need.
pub fn deps_of(example: &Example) -> Vec<PathBuf> {
    std::iter::once(standins())
        .chain(if example.base.is_empty() {
            Vec::new()
        } else {
            crate::support::base_packs(example.base)
        })
        .collect()
}

/// The base packs `names` and every pack they need, each as a game installs it, in
/// `stage` as `<id>.mod` (ladder-on-base): a data pack packed by the engine's data
/// pack packer; a code pack published by the engine's packer from the component its
/// checkout commits, with its browser form, its parity gate staged with the packs it
/// needs. Each is packed from a copy under `root`, never in the base checkout.
pub fn stage_base_packs(root: &Path, names: &[&str], stage: &Path) {
    std::fs::create_dir_all(stage).unwrap();
    for dir in crate::support::base_packs(names) {
        let id = dir.file_name().unwrap().to_string_lossy().into_owned();
        let copy = root.join("base-staged").join(&id);
        crate::support::copy_tree(&dir, &copy);
        let manifest = copy.join("mod.toml");
        let toml = std::fs::read_to_string(&manifest).unwrap();
        let out = stage.join(format!("{id}.mod"));
        let wasm = toml.lines().find_map(|l| {
            l.trim()
                .strip_prefix("wasm")
                .and_then(|r| r.trim().strip_prefix('='))
                .map(|v| v.trim().trim_matches('"').to_string())
        });
        let Some(wasm) = wasm else {
            let packed = cargo_mod::data_pack::pack(&manifest)
                .unwrap_or_else(|e| panic!("{id}: the data pack packs: {e:#}"));
            std::fs::write(&out, packed.bytes).unwrap();
            continue;
        };
        // The packs it needs, for its parity gate's stage.
        let deps: Vec<PathBuf> = crate::support::base_packs(&[id.as_str()])
            .into_iter()
            .filter(|d| *d != dir)
            .collect();
        let started = std::time::Instant::now();
        let published = publish_component(&PublishInput {
            manifest: &manifest,
            component: &copy.join(&wasm),
            out: Some(&out),
            provenance: None,
            assets_validated: false,
            allow_uncompared: false,
            deps: &deps,
        })
        .unwrap_or_else(|e| panic!("{id}: the engine's packer publishes it: {e:#}"));
        eprintln!(
            "{id}: published in {} ms, {} B, parity {} cases",
            started.elapsed().as_millis(),
            published.bytes,
            published.receipt.matched_cases
        );
    }
}

/// Publish `example` from a copy of its folder under `root`: the driver's
/// publication, the packer's own account of it, and the folder.
pub fn publish(
    root: &Path,
    example: &Example,
) -> (patina::driver::Publication, Published, PathBuf) {
    publish_in(root, example, |_| {}, &deps_of(example))
}

/// The grapple as the browser gates run it: base-free. A grapple on base-player
/// can't join the engine's browser harness, whose host bakes the host game
/// canary-station in (base-player and canary-station both designate the player and
/// bind the movement role, which the engine refuses; engine ask
/// `ladder-on-base-engine-asks.md` L3). So its Cooldown and its pull are the
/// compiler's fixtures, of its own mod (as its native live-edit test's motion is),
/// and it depends on no base pack. The browser gates' subject is the mod's predicted
/// and client code in the browser, which this keeps whole.
pub fn grapple_alone(dir: &Path) {
    for (name, fixture) in [("cooldown.pta", "cooldown.pta"), ("pull.pta", "pull.pta")] {
        std::fs::copy(
            repo().join("crates/patina-db/tests/fixtures").join(fixture),
            dir.join("scripts").join(name),
        )
        .unwrap();
    }
    let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
    let alone: String = toml
        .lines()
        .filter(|l| !l.starts_with("base-logic =") && !l.starts_with("base-player ="))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(alone, toml, "the grapple names base-logic and base-player");
    std::fs::write(dir.join("mod.toml"), alone).unwrap();
}

/// What the base-free grapple ([`grapple_alone`]) is built and loaded with: the
/// stand-ins' data (its sounds) alone.
pub fn grapple_alone_deps() -> Vec<PathBuf> {
    vec![standins()]
}

/// [`publish`] of the base-free grapple ([`grapple_alone`]), for the browser gates.
pub fn publish_grapple_alone(root: &Path) -> (patina::driver::Publication, Published, PathBuf) {
    let grapple = EXAMPLES.iter().find(|e| e.id == "patina-grapple").unwrap();
    publish_in(root, grapple, grapple_alone, &grapple_alone_deps())
}

/// [`publish`], the copy changed by `prepare` before it is built with `deps`.
fn publish_in(
    root: &Path,
    example: &Example,
    prepare: impl FnOnce(&Path),
    deps: &[PathBuf],
) -> (patina::driver::Publication, Published, PathBuf) {
    let dir = root.join(example.id);
    copy_sources(example.id, &dir);
    for extra in example.extra {
        let from = repo().join(extra);
        std::fs::copy(&from, dir.join("scripts").join(from.file_name().unwrap())).unwrap();
    }
    prepare(&dir);
    let mut session = Session::open(&dir, deps);
    let packer = EnginePacker::default();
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
