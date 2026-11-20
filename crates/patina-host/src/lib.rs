//! The host model (docs/compiler-architecture.md, "The host").
//!
//! A **host bundle** is four generated files from the engine: the host description
//! (`host.json`), the WIT packages, the payload schemas (`contract.json`'s `payloads`)
//! and the signature list (`signatures.txt`). [`HostBundle`] holds them as typed tables,
//! with the engine's content list (`docs/engine-content`: the keys it ships).
//! The bundle is read from text, never from a file system path, so the compiler runs
//! the same in a browser worker; [`HostBundle::read_dir`] is the native convenience.

pub mod binding;
pub mod description;
pub mod schema;
pub mod value;

use std::collections::BTreeMap;
use std::path::Path;

pub use binding::{BindingId, EventParam, EventSig, MethodSig, ParamSig, Prelude, SurfaceTy};
pub use description::{Effect, HostDescription};
pub use schema::Schemas;
pub use value::Value;

/// The WIT packages of a host, in dependency order: each a directory name and its
/// files' paths and contents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WitSources {
    pub packages: Vec<(String, Vec<(String, String)>)>,
}

impl WitSources {
    /// Parse every package into one resolve.
    pub fn resolve(&self) -> Result<wit_parser::Resolve, String> {
        let mut resolve = wit_parser::Resolve::default();
        for (dir, files) in &self.packages {
            let mut map = wit_parser::SourceMap::new();
            for (path, text) in files {
                map.push_str(path, text.clone());
            }
            let group = map
                .parse()
                .map_err(|(_, e)| format!("WIT package {dir}: {e}"))?;
            resolve
                .push_group(group)
                .map_err(|e| format!("WIT package {dir}: {e}"))?;
        }
        Ok(resolve)
    }
}

/// One host's bundle.
#[derive(Clone, Debug)]
pub struct HostBundle {
    pub description: HostDescription,
    pub schemas: Schemas,
    pub wit: WitSources,
    /// `manifold:core/logging.log` to `sig1:…`.
    pub signatures: BTreeMap<String, String>,
    /// The engine's content list (`docs/engine-content/<crate>.ron`, each file's name
    /// and text, by name): every key the engine ships with no packs loaded. The
    /// backend reads from it the keys a mod names with no data of its own, as the
    /// engine's blocks (`@manifold:air`) [rung 16].
    pub engine_content: Vec<(String, String)>,
    /// A hash of everything above: what the database keys the bundle by.
    pub digest: u64,
}

/// FNV-1a over bytes: a stable digest that needs no dependency.
pub fn fnv1a(bytes: &[u8], mut hash: u64) -> u64 {
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

impl HostBundle {
    /// Build a bundle from its files' text. `wit_order` is the WIT directory's `ORDER`
    /// file (package directories, dependencies first).
    pub fn from_texts(
        host_json: &str,
        contract_json: &str,
        signatures_txt: &str,
        wit: WitSources,
    ) -> Result<Self, String> {
        let description = HostDescription::parse(host_json)?;
        let contract: serde_json::Value =
            serde_json::from_str(contract_json).map_err(|e| format!("contract.json: {e}"))?;
        let schemas = Schemas::from_contract(&contract)?;
        let mut signatures = BTreeMap::new();
        for line in signatures_txt.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((name, sig)) = line.split_once(' ') {
                signatures.insert(name.to_string(), sig.trim().to_string());
            }
        }
        let mut digest = FNV_OFFSET;
        for part in [host_json, contract_json, signatures_txt] {
            digest = fnv1a(part.as_bytes(), digest);
        }
        for (_, files) in &wit.packages {
            for (path, text) in files {
                digest = fnv1a(path.as_bytes(), digest);
                digest = fnv1a(text.as_bytes(), digest);
            }
        }
        Ok(HostBundle {
            description,
            schemas,
            wit,
            signatures,
            engine_content: Vec::new(),
            digest,
        })
    }

    /// The bundle with the engine's content list: each file's name and text, in name
    /// order. The digest covers it.
    pub fn with_engine_content(mut self, files: Vec<(String, String)>) -> Self {
        for (name, text) in &files {
            self.digest = fnv1a(name.as_bytes(), self.digest);
            self.digest = fnv1a(text.as_bytes(), self.digest);
        }
        self.engine_content = files;
        self
    }

    /// Read a bundle from a WIT directory holding `host.json`, `contract.json`, `ORDER`
    /// and the packages, and a signature list.
    pub fn read_dir(wit_dir: &Path, signatures: &Path) -> Result<Self, String> {
        let read =
            |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
        let order = read(&wit_dir.join("ORDER"))?;
        let mut wit = WitSources::default();
        for dir in order
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let mut files = Vec::new();
            let pkg = wit_dir.join(dir);
            let mut entries: Vec<_> = std::fs::read_dir(&pkg)
                .map_err(|e| format!("{}: {e}", pkg.display()))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "wit"))
                .collect();
            entries.sort();
            for path in entries {
                files.push((
                    format!("{dir}/{}", path.file_name().unwrap().to_string_lossy()),
                    read(&path)?,
                ));
            }
            wit.packages.push((dir.to_string(), files));
        }
        HostBundle::from_texts(
            &read(&wit_dir.join("host.json"))?,
            &read(&wit_dir.join("contract.json"))?,
            &read(signatures)?,
            wit,
        )
    }

    /// Manifold's bundle, from an engine checkout: its contract's files and its
    /// content list.
    pub fn read_manifold_checkout(engine: &Path) -> Result<Self, String> {
        let bundle = HostBundle::read_dir(
            &engine.join("crates/manifold-wasm-abi/wit"),
            &engine.join("crates/manifold-contract/signatures.txt"),
        )?;
        Ok(bundle.with_engine_content(read_engine_content(engine)?))
    }

    /// `manifold:entity/messages` + `tell` to its signature hash.
    pub fn signature(&self, interface: &str, function: &str) -> Option<&str> {
        self.signatures
            .get(&format!("{interface}.{function}"))
            .map(String::as_str)
    }
}

/// Where an engine checkout keeps its content list.
pub const ENGINE_CONTENT_DIR: &str = "docs/engine-content";

/// The `.ron` files of an engine checkout's content list, by name.
pub fn read_engine_content(engine: &Path) -> Result<Vec<(String, String)>, String> {
    let dir = engine.join(ENGINE_CONTENT_DIR);
    let entries = std::fs::read_dir(&dir).map_err(|e| {
        format!(
            "{}: {e}: the engine's content list, which says which keys the engine ships",
            dir.display()
        )
    })?;
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "ron"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok((p.file_name().unwrap().to_string_lossy().into_owned(), text))
        })
        .collect()
}
