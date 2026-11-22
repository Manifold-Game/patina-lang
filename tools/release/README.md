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
| `stage-site.sh` | Linux | lays out `patina/<version>/` as `docs.manifold.quest` would serve it (archives, install scripts, `release-key.pub`, `index.html`), writes `SHA256SUMS` over them and signs it |
| `sign.sh`, `verify.sh` | Linux | sign a folder's `SHA256SUMS` with the release key; check the signature and every digest |
| `publish.sh` | Linux | uploads a staged release to the docs host. **Never run yet**: a dry run by default, and `--apply` needs `PATINA_PUBLISH_APPROVED=<version>` |
| `release-key.pub` | | the release key's public half, also written into `install.sh` and `install.ps1` |
| `hosting/` | | the host's layout and the Caddy route the docs site needs |
| `test-release.sh` | Linux | the pipeline end to end on a stand-in release: stage, sign, install, refusals, publish's plan |

**Releasing is the owner's call.** The owner decided where releases live
(`docs.manifold.quest/patina/<version>/`, Q2) and how they are signed (Q3), so the pipeline is
ready, but nothing has been uploaded or published: that waits on the name (Q8).
- **Signing.** `SHA256SUMS` is signed with `ssh-keygen -Y sign` (namespace `patina-release`) by
  an ed25519 key kept off every repository, at `~/.config/patina-release/release_ed25519` on the
  release machine (`PATINA_RELEASE_KEY`). Its public half is `release-key.pub`, and the same line
  is in `install.sh` (`RELEASE_KEY`) and `install.ps1` (`$ReleaseKey`), which verify the
  signature before installing anything. `test-release.sh` checks that the three agree.
- **A new key** (lost or rotated): generate it with
  `ssh-keygen -t ed25519 -C patina-release -f ~/.config/patina-release/release_ed25519`, then
  replace `release-key.pub` and the line in both install scripts. Releases signed with the old
  key no longer install with the new scripts.
- `patina publish` still needs Node and Chromium for the parity gate (Q1).

## Releasing one

1. Build each archive with one version: `build.sh --version <v>` on Linux, and `build.ps1
   -Version <v>` on the desktop (below). Bring the Windows `.zip` and its `SHA256SUMS` to the
   laptop.
2. `tools/release/stage-site.sh --version <v> <linux .tar.gz> <windows .zip>` writes
   `target/release-site/patina/<v>/` and `patina/latest.txt`, and signs `SHA256SUMS`.
3. Check it: install from the folder (`install.sh --from target/release-site/patina/<v>`), and on
   Windows `install.ps1 -From <folder> -NoPath`, then the checks below.
4. `tools/release/publish.sh --version <v>` prints the upload plan. Publishing it is
   `PATINA_PUBLISH_APPROVED=<v> tools/release/publish.sh --version <v> --apply`, after the docs
   site's Caddy file has the route in `hosting/manifold-docs.patina.caddy`.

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
- **Tampering is refused.** `test-release.sh` covers it with a stand-in release: an archive
  changed after signing, a `SHA256SUMS` changed or signed by another key, and no signature.
- **The tests:** `cargo test -p patina --test install_cli` and the library's unit tests. On the
  engine: `manifold-jco-glue`'s golden test and cargo-mod's suite with
  `MANIFOLD_RUN_JCO_TESTS=1`.
