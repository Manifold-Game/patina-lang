//! `patina publish`: a mod built to ship, then packed for delivery by the engine's own
//! packer, which gives it its browser form (rung 15).
//!
//! A delivery `.mod` is more than the component: the engine checks the declarations,
//! derives the contract summary a browser loads the mod by (with the component's hash,
//! which the `contract.toml` beside a mod folder leaves out), transpiles the browser
//! bundle with its pinned jco, proves Wasmtime/jco parity in Chromium and packs the
//! archive. All of that is the engine's, and the compiler's workspace never builds the
//! engine, so the driver runs the engine's packer as a process: `cargo mod publish` of
//! the `cargo-mod` a modder installs for the SDK, handed the built component.
//! [`Packer`] is that seam, [`CargoMod`] the process; the driver's tests stand in for
//! it. (`Session::publish` in [`crate::driver`] is the command.)

use std::path::{Path, PathBuf};
use std::process::Command;

/// The engine's packer, as the driver reaches it.
pub trait Packer {
    /// The SDK track it packs for (`0.2`), or why it can't say.
    fn sdk(&self) -> Result<String, String>;

    /// Pack the mod whose `mod.toml` is `manifest`, with the component at `component`,
    /// into `<id>.mod` beside the manifest; `deps` are the folders of the mods it was
    /// built with, which the packer's parity gate loads beside it. What it said, a line
    /// each; or, when it refused (having written no archive), what it said of why.
    fn publish(
        &self,
        manifest: &Path,
        component: &Path,
        deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>>;

    /// Pack the contract mod (`kind = "contract"`) whose `mod.toml` is `manifest` into
    /// `<id>.mod` beside it: a mod without code, packed as a data pack is (the
    /// engine's E3) [X2; crossmod-1 K]. As [`Packer::publish`] answers.
    fn pack_contract(&self, manifest: &Path) -> Result<Vec<String>, Vec<String>> {
        let _ = manifest;
        Err(vec![format!("{} can't pack a contract mod", self.name())])
    }

    /// How a message names it.
    fn name(&self) -> String;
}

/// The engine's `cargo-mod`, run as `cargo` runs it (`cargo-mod mod …`):
/// `cargo mod --version` names its SDK, and `cargo mod publish --manifest <mod.toml>
/// --component <component> [--dep <folder>]...` packs a component built elsewhere (the
/// engine's E1), its parity gate loading each `--dep` beside it (E7).
pub struct CargoMod {
    pub path: PathBuf,
    /// Publish though the parity gate could not compare a case
    /// (`--allow-uncompared`): the receipt records it.
    pub allow_uncompared: bool,
}

impl CargoMod {
    /// The one at `path`.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        CargoMod {
            path: path.into(),
            allow_uncompared: false,
        }
    }

    /// The one on the `PATH`, as `cargo mod` finds it.
    pub fn installed() -> Self {
        Self::at("cargo-mod")
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.path);
        c.arg("mod");
        c
    }
}

/// Every non-empty line of a process's output, its standard output first.
fn lines(out: &std::process::Output) -> Vec<String> {
    [&out.stdout, &out.stderr]
        .into_iter()
        .flat_map(|bytes| {
            String::from_utf8_lossy(bytes)
                .lines()
                .map(str::trim_end)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .collect()
}

impl Packer for CargoMod {
    fn sdk(&self) -> Result<String, String> {
        let out = self
            .command()
            .arg("--version")
            .output()
            .map_err(|e| format!("{} could not be run: {e}", self.name()))?;
        let said = lines(&out).join(" ");
        if !out.status.success() {
            return Err(format!("`{} mod --version` failed: {said}", self.name()));
        }
        sdk_of(&said).ok_or_else(|| format!("`{} mod --version` names no SDK: {said}", self.name()))
    }

    fn publish(
        &self,
        manifest: &Path,
        component: &Path,
        deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>> {
        let out = self
            .command()
            .arg("publish")
            .arg("--manifest")
            .arg(manifest)
            .arg("--component")
            .arg(component)
            .args(self.allow_uncompared.then_some("--allow-uncompared"))
            .args(
                deps.iter()
                    .flat_map(|d| [std::ffi::OsStr::new("--dep"), d.as_os_str()]),
            )
            .output()
            .map_err(|e| vec![format!("{} could not be run: {e}", self.name())])?;
        let said = lines(&out);
        if out.status.success() {
            // Its own lines; what the tools it runs print (npm, jco's file table) is left
            // out of a publish that succeeded.
            Ok(said
                .into_iter()
                .filter(|l| l.starts_with("cargo-mod:"))
                .collect())
        } else {
            Err(said)
        }
    }

    fn pack_contract(&self, manifest: &Path) -> Result<Vec<String>, Vec<String>> {
        // `cargo mod build` packs a mod without code as a data pack, a contract
        // among them (the engine's E3).
        let out = self
            .command()
            .arg("build")
            .arg("--manifest")
            .arg(manifest)
            .output()
            .map_err(|e| vec![format!("{} could not be run: {e}", self.name())])?;
        let said = lines(&out);
        if out.status.success() {
            Ok(said
                .into_iter()
                .filter(|l| l.starts_with("cargo-mod:"))
                .collect())
        } else {
            Err(said)
        }
    }

    fn name(&self) -> String {
        self.path.to_string_lossy().replace('\\', "/")
    }
}

/// The SDK a `cargo mod --version` line names: `cargo-mod 0.2.0 (SDK 0.2, engine …)`
/// gives `0.2`.
pub fn sdk_of(version: &str) -> Option<String> {
    let rest = &version[version.find("(SDK ")? + "(SDK ".len()..];
    let end = rest.find([',', ')'])?;
    let sdk = rest[..end].trim();
    (!sdk.is_empty()).then(|| sdk.to_string())
}

/// The SDK track of a contract version: its `MAJOR.MINOR` (`0.2.0` gives `0.2`), as the
/// engine's tool reckons it.
pub fn track_of(version: &str) -> Option<String> {
    let mut parts = version.split('.');
    let (major, minor) = (parts.next()?, parts.next()?);
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (numeric(major) && numeric(minor)).then(|| format!("{major}.{minor}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sdk_is_read_from_the_version_line() {
        assert_eq!(
            sdk_of("cargo-mod 0.2.0 (SDK 0.2, engine 583b1dac54ab)").as_deref(),
            Some("0.2")
        );
        assert_eq!(sdk_of("cargo-mod 0.2.0 (SDK 0.2)").as_deref(), Some("0.2"));
        assert_eq!(sdk_of("cargo-mod 0.2.0"), None);
        assert_eq!(sdk_of("cargo-mod 0.2.0 (SDK )"), None);
    }

    #[test]
    fn a_contract_version_gives_its_track() {
        assert_eq!(track_of("0.2.0").as_deref(), Some("0.2"));
        assert_eq!(track_of("0.2").as_deref(), Some("0.2"));
        assert_eq!(track_of("1.4.7").as_deref(), Some("1.4"));
        assert_eq!(track_of("0"), None);
        assert_eq!(track_of("x.2.0"), None);
    }
}
