//! What an installed `patina` ships with, found beside its own binary (the creator
//! toolchain, FL T02): the host bundle of each SDK it carries, so no engine checkout is
//! needed, and the engine's packer, so `patina publish` needs no `cargo install`.
//!
//! An install is a folder, as the release archive unpacks:
//!
//! ```text
//! bin/patina(.exe)
//! bin/cargo-mod(.exe)                               the engine's packer for the SDK
//! sdk/<track>/crates/manifold-wasm-abi/wit/…        host.json, contract.json, ORDER, the packages
//! sdk/<track>/crates/manifold-contract/signatures.txt
//! sdk/<track>/docs/engine-content/*.ron
//! sdk/<track>/SDK.toml                              the engine commit and contract it came from
//! ```
//!
//! An SDK folder has an engine checkout's layout for the three paths the host bundle is
//! read from, so it is used exactly as `--engine` would use a checkout. A mod picks its SDK
//! by `[package] sdk` in its `mod.toml`. A binary that is not in an install's `bin/` (a
//! `cargo build` of the compiler) has none of this, and needs `--engine` as before.

use std::path::{Path, PathBuf};

/// The version a release build was given (`PATINA_RELEASE_VERSION` when it was built),
/// or the workspace's, for a build from source.
pub fn version() -> &'static str {
    option_env!("PATINA_RELEASE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// The commit a release build was made from (`PATINA_BUILD_COMMIT`), when it says.
pub fn commit() -> Option<&'static str> {
    option_env!("PATINA_BUILD_COMMIT").filter(|c| !c.is_empty())
}

/// The install folder of the running binary.
pub fn root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // A link to the binary (`~/.local/bin/patina`) names the install it points into.
    // Windows reaches an install through a junction (`current`), which names it as it
    // is, and its canonical paths are verbatim (`\\?\C:\…`): there the path is kept.
    #[cfg(not(windows))]
    let exe = exe.canonicalize().unwrap_or(exe);
    root_of(&exe)
}

/// The install folder of a binary at `exe`: the folder holding the `bin/` it sits in.
/// None for a binary anywhere else.
pub fn root_of(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    bin.parent().map(Path::to_path_buf)
}

/// Whether `dir` holds a host bundle in an engine checkout's layout.
pub fn is_bundle(dir: &Path) -> bool {
    dir.join("crates/manifold-wasm-abi/wit/host.json").is_file()
        && dir
            .join("crates/manifold-contract/signatures.txt")
            .is_file()
        && dir.join(patina_host::ENGINE_CONTENT_DIR).is_dir()
}

/// The SDK tracks the install at `root` carries, in order.
pub fn sdks(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join("sdk")) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| is_bundle(&e.path()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

/// The SDK folder of the install at `root` for a mod built for SDK `track` (`0.2`); with
/// no track, the one SDK the install carries (none when it carries several, which a mod
/// must then choose between).
pub fn sdk(root: &Path, track: Option<&str>) -> Option<PathBuf> {
    let dir = match track {
        Some(t) => root.join("sdk").join(t),
        None => match sdks(root).as_slice() {
            [one] => root.join("sdk").join(one),
            _ => return None,
        },
    };
    is_bundle(&dir).then_some(dir)
}

/// The engine's packer in the install at `root`.
pub fn packer(root: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "cargo-mod.exe"
    } else {
        "cargo-mod"
    };
    let p = root.join("bin").join(name);
    p.is_file().then_some(p)
}

/// `[package]`'s `key` from a `mod.toml`'s text (`sdk = "0.2"` gives `0.2`).
pub fn package_value(text: &str, key: &str) -> Option<String> {
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).trim().to_string();
            continue;
        }
        if section != "package" {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() != key {
            continue;
        }
        // The value is the quoted text: a `#` after it starts a comment.
        let v = v.trim();
        let v = match v.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
            Some((quoted, _)) => quoted.to_string(),
            None => v.split('#').next().unwrap_or("").trim().to_string(),
        };
        return (!v.is_empty()).then_some(v);
    }
    None
}

/// The SDK track the mod in `dir` names (`[package] sdk` of its `mod.toml`).
pub fn track_of_mod(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("mod.toml")).ok()?;
    package_value(&text, "sdk")
}

/// The host bundle for the mod in `dir`, from the running binary's install: its SDK's
/// folder, used as an engine checkout.
pub fn engine_for_mod(dir: &Path) -> Option<PathBuf> {
    sdk(&root()?, track_of_mod(dir).as_deref())
}

/// What an SDK folder says it came from: `SDK.toml`'s `engine` and `contract`.
pub fn sdk_origin(dir: &Path) -> (Option<String>, Option<String>) {
    let Ok(text) = std::fs::read_to_string(dir.join("SDK.toml")) else {
        return (None, None);
    };
    let value = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    (value("engine"), value("contract"))
}

/// `patina --version`: the version, then each SDK the install carries and its packer.
pub fn describe() -> String {
    let mut out = format!("patina {}", version());
    if let Some(c) = commit() {
        out.push_str(&format!(" ({c})"));
    }
    out.push('\n');
    let Some(root) = root() else {
        out.push_str("not installed with an SDK: name the engine checkout with --engine\n");
        return out;
    };
    let tracks = sdks(&root);
    if tracks.is_empty() {
        out.push_str(&format!("no SDK in {}\n", root.display()));
    }
    for t in tracks {
        let (engine, contract) = sdk_origin(&root.join("sdk").join(&t));
        out.push_str(&format!("SDK {t}"));
        if let Some(c) = contract {
            out.push_str(&format!(", contract {c}"));
        }
        if let Some(e) = engine {
            out.push_str(&format!(", engine {e}"));
        }
        out.push('\n');
    }
    match packer(&root) {
        Some(p) => out.push_str(&format!("packer {}\n", p.display())),
        None => out.push_str("no packer: `patina publish` needs --cargo-mod <path>\n"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the target directory's scratch space (never the system's
    /// temporary folder, which may be memory).
    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/install-tests")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn bundle(at: &Path) {
        let wit = at.join("crates/manifold-wasm-abi/wit");
        std::fs::create_dir_all(&wit).unwrap();
        std::fs::write(wit.join("host.json"), "{}").unwrap();
        std::fs::create_dir_all(at.join("crates/manifold-contract")).unwrap();
        std::fs::write(at.join("crates/manifold-contract/signatures.txt"), "").unwrap();
        std::fs::create_dir_all(at.join("docs/engine-content")).unwrap();
    }

    #[test]
    fn an_install_is_the_folder_above_bin() {
        assert_eq!(
            root_of(Path::new("/opt/patina/bin/patina")),
            Some(PathBuf::from("/opt/patina"))
        );
        assert_eq!(root_of(Path::new("/work/target/release/patina")), None);
    }

    #[test]
    fn a_mod_s_sdk_picks_its_bundle() {
        let root = scratch("picks");
        bundle(&root.join("sdk/0.2"));
        assert_eq!(sdk(&root, Some("0.2")), Some(root.join("sdk/0.2")));
        assert_eq!(sdk(&root, Some("0.3")), None);
        // With one SDK, a mod that names none takes it.
        assert_eq!(sdk(&root, None), Some(root.join("sdk/0.2")));
        // With two, it must name one.
        bundle(&root.join("sdk/0.3"));
        assert_eq!(sdk(&root, None), None);
        assert_eq!(sdks(&root), ["0.2", "0.3"]);
        // A folder without the three paths is no SDK.
        std::fs::create_dir_all(root.join("sdk/0.9/crates")).unwrap();
        assert_eq!(sdk(&root, Some("0.9")), None);
        assert_eq!(sdks(&root), ["0.2", "0.3"]);
    }

    #[test]
    fn the_packer_sits_in_bin() {
        let root = scratch("packer");
        assert_eq!(packer(&root), None);
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let name = if cfg!(windows) {
            "cargo-mod.exe"
        } else {
            "cargo-mod"
        };
        std::fs::write(root.join("bin").join(name), "").unwrap();
        assert_eq!(packer(&root), Some(root.join("bin").join(name)));
    }

    #[test]
    fn mod_toml_names_its_sdk() {
        let text = "[package]\nid = \"m\"\nsdk = \"0.2\"   # the track\n\n[deps]\nsdk = \"9\"\n";
        assert_eq!(package_value(text, "sdk").as_deref(), Some("0.2"));
        assert_eq!(package_value(text, "id").as_deref(), Some("m"));
        assert_eq!(package_value("[package]\nid = \"m\"\n", "sdk"), None);
    }

    #[test]
    fn sdk_toml_says_where_it_came_from() {
        let root = scratch("origin");
        std::fs::write(
            root.join("SDK.toml"),
            "track = \"0.2\"\ncontract = \"0.2.0\"\nengine = \"7a5f8818d7\"\n",
        )
        .unwrap();
        assert_eq!(
            sdk_origin(&root),
            (Some("7a5f8818d7".into()), Some("0.2.0".into()))
        );
    }
}
