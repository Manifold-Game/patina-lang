//! A tool, not a check (ignored): release every base pack that holds code, in place,
//! in the linked manifold-base checkout (`PATINA_MANIFOLD_BASE`, or `base/` at the top
//! of this repository): its release build (no drafts) written to its `[package] wasm`,
//! and its shape ledger (`.patina/shapes.txt`) with the release's rows (D09;
//! base-lib-1 Q2, Q3: a base version bump is a release, and the ledger is committed with
//! it). The archive a packer writes is the component, copied, then removed (base ignores
//! `*.mod`): cargo-mod's parity gate is base's release step once its engine pin has
//! Patina's host (L2).
//!
//! ```text
//! PATINA_MANIFOLD_BASE=<checkout> cargo test -p patina --test base_release -- --ignored
//! ```
//!
//! `PATINA_BASE_RELEASE_ONLY=base-logic,base-player` releases only the packs it names:
//! a change to one pack's code, released without its siblings.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use patina::disk::RealDisk;
use patina::driver::{EngineCheckout, Session};
use patina::publish::Packer;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A packer that packs in place: the archive is the component it is handed, copied.
struct InPlace {
    sdk: String,
    archive: PathBuf,
}

impl Packer for InPlace {
    fn sdk(&self) -> Result<String, String> {
        Ok(self.sdk.clone())
    }

    fn publish(
        &self,
        _manifest: &Path,
        component: &Path,
        _deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>> {
        std::fs::copy(component, &self.archive).map_err(|e| vec![e.to_string()])?;
        Ok(Vec::new())
    }

    fn name(&self) -> String {
        "in-place".to_string()
    }
}

/// A `[package]` field of a `mod.toml`.
fn package_field(toml: &str, key: &str) -> Option<String> {
    let mut in_package = false;
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && in_package
            && k.trim() == key
        {
            return Some(v.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// Every mod a `mod.toml`'s `[deps]` names, `(id, optional)`.
fn deps(toml: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut in_deps = false;
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_deps = line == "[deps]";
            continue;
        }
        if let Some((k, v)) = line.split_once('=').filter(|_| in_deps) {
            out.push((
                k.trim().trim_matches('"').to_string(),
                v.contains("optional") && v.contains("true"),
            ));
        }
    }
    out
}

/// The packs `pack` is built with: each it depends on (an optional one too), and what
/// each of those requires, closed over.
fn with_of(base: &Path, pack: &str) -> Vec<PathBuf> {
    fn visit(base: &Path, id: &str, required_only: bool, out: &mut Vec<PathBuf>) {
        let dir = base.join(id);
        let Ok(toml) = std::fs::read_to_string(dir.join("mod.toml")) else {
            return;
        };
        for (dep, optional) in deps(&toml) {
            if required_only && optional {
                continue;
            }
            let d = base.join(&dep);
            if !out.contains(&d) {
                out.push(d);
                visit(base, &dep, true, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(base, pack, false, &mut out);
    out
}

#[test]
#[ignore = "a tool: releases the linked base checkout's code packs in place"]
fn release_the_base_packs_that_hold_code() {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("engine"));
    let base = std::env::var_os("PATINA_MANIFOLD_BASE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    let mut packs: Vec<String> = std::fs::read_dir(&base)
        .expect("a base checkout")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("base-"))
        .collect();
    packs.sort();
    if let Ok(only) = std::env::var("PATINA_BASE_RELEASE_ONLY") {
        let only: Vec<&str> = only.split(',').map(str::trim).collect();
        packs.retain(|p| only.contains(&p.as_str()));
    }
    let mut released = Vec::new();
    for id in packs {
        let dir = base.join(&id);
        let Ok(toml) = std::fs::read_to_string(dir.join("mod.toml")) else {
            continue;
        };
        if package_field(&toml, "kind").as_deref() != Some("game-module") {
            continue;
        }
        let with = with_of(&base, &id);
        let mut session = Session::open(
            Rc::new(RealDisk),
            Rc::new(EngineCheckout(engine.clone())),
            &dir,
            &with,
        )
        .unwrap_or_else(|e| panic!("{id}: {e}"));
        let sdk =
            patina::publish::track_of(&session.db.backend.bundle().description.contract_version)
                .expect("the host bundle names an SDK track");
        let archive = dir.join(format!("{id}.mod"));
        let packer = InPlace {
            sdk,
            archive: archive.clone(),
        };
        let p = session
            .publish(&packer)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        for line in p.build.diagnostics.iter().chain(&p.build.notes) {
            eprintln!("{id}: {line}");
        }
        assert!(p.build.built, "{id} doesn't build: {}", p.summary);
        assert!(p.archive.is_some(), "{id}: {}", p.summary);
        let _ = std::fs::remove_file(&archive);
        assert!(
            dir.join(".patina/shapes.txt").is_file(),
            "{id}: no ledger written"
        );
        released.push(id);
    }
    eprintln!("released: {released:?}");
    assert!(!released.is_empty(), "no base pack holds code");
}

/// Base `c9614c4`: each base pack that holds code carries its shape ledger,
/// `.patina/shapes.txt`, a row per part and released version (D09), and base-vitals,
/// whose `Health.hurt` deals damage to things others placed, lists the engine's
/// `gameplay.damage` node in its `uses`. Read from the linked base checkout; without
/// one the test has nothing to read and passes.
#[test]
fn each_base_code_pack_carries_its_ledger_and_vitals_its_damage_node() {
    let base = std::env::var_os("PATINA_MANIFOLD_BASE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    let Ok(entries) = std::fs::read_dir(&base) else {
        return;
    };
    let mut with_code = Vec::new();
    for e in entries.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let dir = e.path();
        if !id.starts_with("base-") || !dir.join("scripts").is_dir() {
            continue;
        }
        let ledger = std::fs::read_to_string(dir.join(".patina/shapes.txt"))
            .unwrap_or_else(|e| panic!("{id}: no .patina/shapes.txt: {e}"));
        let rows: Vec<&str> = ledger
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .collect();
        assert!(!rows.is_empty(), "{id}: an empty ledger");
        for row in rows {
            let mut words = row.split(' ');
            let (part, version) = (words.next(), words.next());
            assert!(
                part.is_some_and(|p| !p.is_empty())
                    && version.is_some_and(|v| v.parse::<u32>().is_ok()),
                "{id}: a row is a part and its released version: {row:?}"
            );
        }
        with_code.push(id);
    }
    if with_code.is_empty() {
        return;
    }
    assert!(
        with_code.iter().any(|p| p == "base-vitals"),
        "{with_code:?}"
    );
    let toml = std::fs::read_to_string(base.join("base-vitals/mod.toml")).unwrap();
    let uses = toml
        .lines()
        .find(|l| l.trim_start().starts_with("uses"))
        .expect("base-vitals lists what it uses");
    assert!(uses.contains("\"gameplay.damage\""), "{uses}");
}
