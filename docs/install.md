# Installing Patina: the creator toolchain

A creator installs one archive per platform, and needs nothing else to check, build, format,
edit and publish a mod. That means no engine checkout, cargo, Node or jco. Publishing still
runs the packer's browser parity gate, which needs Node and Chromium until it can run
somewhere else. The [1.0 checklist](patina-1.0.md) (criterion 6) tracks that, with the
open questions in the creator-toolchain spec.

No release is published yet: publishing waits on the owner. Releases will live at
`https://docs.manifold.quest/patina/<version>/`, each with a signed `SHA256SUMS`, and the
scripts build, sign and install one locally.

## What an archive holds

```
patina-<version>-<target>/
  bin/patina(.exe)        the compiler, the formatter (`patina fmt`), the language server
                          (`patina lsp`) and `patina publish`
  bin/cargo-mod(.exe)     Manifold's packer for the SDK, which `patina publish` runs
  sdk/<track>/            the host bundle of each SDK the release supports
    crates/manifold-wasm-abi/wit/        host.json, contract.json, ORDER, the WIT packages
    crates/manifold-contract/signatures.txt
    docs/engine-content/*.ron            the keys the engine ships
    SDK.toml                             the engine commit and contract it was copied from
  install.sh | install.ps1
  README.txt, VERSION, MANIFEST.sha256   (every file's SHA-256, which the install checks)
```

An SDK folder has an engine checkout's layout for the three paths the host bundle is read
from, so `patina` uses it exactly as it would use `--engine <checkout>`.

## How an installed `patina` finds what it needs

- **The host bundle.** `check`, `build`, `watch`, `publish` and `lsp` use `--engine`, then
  `PATINA_MANIFOLD_ENGINE`, then (`lsp` only) an `engine/` checkout above the mod. With none
  of those, they use the install's `sdk/<track>/`, where the track is the mod's own
  `[package] sdk` in `mod.toml`. An install that carries one SDK serves a mod that names none.
  A mod naming an SDK the install doesn't carry is told so, with the tracks it has.
- **The packer.** `publish` runs `--cargo-mod <path>` when given, then the install's
  `bin/cargo-mod`, then `cargo-mod` on the `PATH`. The packer must pack for the SDK of the host
  bundle, as before.
- **`patina --version`** prints the version and the commit it was built from, each SDK with its
  contract and engine commit, and the packer.

A `patina` built from source (`cargo build`) sits outside an install's `bin/`. It has none of
this and needs `--engine`, as before.

## Building an archive

On Linux (and macOS, once there is a Mac):

```bash
tools/release/build.sh [--engine <checkout>] [--out <dir>] [--version <v>]
```

On Windows:

```powershell
powershell -ExecutionPolicy Bypass -File tools\release\build.ps1 [-Engine <checkout>] [-Out <dir>] [-Version <v>]
```

Each script:
- builds `patina` with the `dist` profile (`release` with thin LTO and no symbols);
- builds `cargo-mod` with the engine's `release` profile, in the engine's own target folder;
- copies the SDK and writes the manifest;
- checks that the packer packs for the bundle's SDK;
- packs `patina-<version>-<target>.tar.gz` (or `.zip`) with its digest in `SHA256SUMS`.

The engine is the `engine` link unless named, and its commit is the one the archive's SDK
names. Without `--version`, the version is `0.0.0-local.<commit>`.

## Installing

On Linux, from a release folder (a URL or a path), an archive, or run inside an unpacked
release:

```bash
sh install.sh --from https://docs.manifold.quest/patina/<version>/
./install.sh --archive <patina-….tar.gz> [--unsigned]
./install.sh [--prefix <dir>] [--no-link]
```

It installs to `<prefix>/share/patina/<version>/` (default prefix `~/.local`) and links
`<prefix>/bin/patina` to it.

On Windows:

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1 -From https://docs.manifold.quest/patina/<version>/
powershell -ExecutionPolicy Bypass -File install.ps1 -Archive <patina-….zip> [-Unsigned]
powershell -ExecutionPolicy Bypass -File install.ps1 [-Prefix <dir>] [-NoPath]
```

It installs to `<Prefix>\<version>` (default `%LOCALAPPDATA%\Programs\Patina`), points the
junction `<Prefix>\current` at it, and puts `<Prefix>\current\bin` on the user's `PATH`.

Both scripts:
- with `--from` or `--archive`, check that `SHA256SUMS` is signed by the release key (its
  public half is written into each script, and is `release-key.pub` in every release folder),
  using `ssh-keygen` from OpenSSH (on Windows, its built-in OpenSSH client);
- then check the archive against its digest in `SHA256SUMS`, and every file against
  `MANIFEST.sha256`, before installing anything;
- refuse an archive with no signature, unless given `--unsigned` (`-Unsigned`) for a local build;
- inside an unpacked release, have no signature to check, and check the files against the
  manifest only;
- run the installed `patina --version`;
- remove what they installed when given `--uninstall` (`-Uninstall`).

`--from` downloads `SHA256SUMS`, its signature and this platform's archive from the release
folder, and nothing else.
