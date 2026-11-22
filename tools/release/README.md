# tools/release: the creator toolchain's archives

These scripts build and install Patina's creator toolchain: one archive per platform that
holds `patina`, the engine's packer (`cargo-mod`) and the host bundle of each SDK it supports.
[docs/install.md](../../docs/install.md) says what a creator gets. This page is for whoever
builds a release.

| Script | Runs on | Does |
|---|---|---|
| `build.sh` | Linux (macOS once there is a Mac) | builds `patina` (`--profile dist`) and `cargo-mod` (`--release`, in the engine's own target folder), copies `sdk/<track>/`, and packs `patina-<version>-<target>.tar.gz` with `SHA256SUMS` |
| `build.ps1` | Windows | the same, as a `.zip` |
| `install.sh` | Linux, macOS | checks `SHA256SUMS` and `MANIFEST.sha256`, installs to `<prefix>/share/patina/<version>/` and links `<prefix>/bin/patina` |
| `install.ps1` | Windows | checks the same, installs to `<Prefix>\<version>`, points `<Prefix>\current` at it, and puts its `bin` on the user's `PATH` |
| `README.txt` | | the archive's README; `@VERSION@`, `@TARGET@`, `@TRACK@`, `@ENGINE@` and `@COMMIT@` are filled in by the build |

**Releasing is the owner's call.** Nothing here uploads, signs or publishes. Where archives are
hosted, how they are signed, and where the packer's browser parity gate runs are open questions
in the creator-toolchain spec. Until they are decided:
- the install scripts take a local archive only;
- `patina publish` still needs Node and Chromium for the parity gate.

## Building one

- **The engine** is the `engine` link (or `--engine` / `-Engine`). Its commit is the one the
  archive's `sdk/<track>/SDK.toml` and `cargo-mod --version` name.
- **The version** is `--version` / `-Version` (or `PATINA_RELEASE_VERSION`). With none, it is
  `0.0.0-local.<commit>`.
- **On the desktop**, a Windows archive builds from the committed HEAD:

  ```bash
  patina-desktop-run <worktree> <slot> "powershell -NoProfile -ExecutionPolicy Bypass -File tools\release\build.ps1 -Out <dir>"
  ```

  Set `PATINA_BUILD_COMMIT` and `PATINA_ENGINE_COMMIT` when git can't be asked there. The engine
  builds in `<CARGO_TARGET_DIR>-engine`, one target folder per tree.
- **Each build checks what it packed:** `patina --version` lists the SDK, and the packer must pack
  for the bundle's SDK, or the build fails.

## What to check before handing one out

- **Install round trip.** Install it into a scratch prefix, with `-NoPath` on Windows. Then:
  - check a mod with no engine named (`patina check <mod>`, with `PATINA_MANIFOLD_ENGINE` unset);
  - run `patina fmt --check`;
  - run a real `patina publish` of a test mod, which goes through the installed packer, its
    in-process transpile and the parity gate;
  - uninstall.
- **A tampered archive is refused.** Append a byte to a copy of it, keep its `SHA256SUMS` line,
  and expect the install to refuse it.
- **The tests:** `cargo test -p patina --test install_cli` and the library's unit tests. On the
  engine: `manifold-jco-glue`'s golden test and cargo-mod's suite with
  `MANIFOLD_RUN_JCO_TESTS=1`.
