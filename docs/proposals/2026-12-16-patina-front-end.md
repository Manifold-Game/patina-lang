# Proposal: one `patina` command for every host (2026-12-16)

**Status:** accepted 2026-12-16, building. The owner approved it as recommended:

1. **B**, a front-end that runs `patina-<host>` programs;
2. a `patina.toml` must name its host;
3. the extension's `patina.hosts` setting is removed (the extension's step, 0.4.0);
4. it lands as preview.6;
5. bundling the toy with Manifold's installer is deferred.

Built so far, in patina-lang (branch `feat/front-end`): the front-end
(`patina_cli::front`, binary `patina` of `patina-cli`), `HostFactory::manifests`,
`--describe` and `PATINA_PROGRAM` in `main_with`, and the toy's binary renamed
`patina-toy`. `docs/hosts.md`, section 6, is the protocol as built. Where it settles
what this page left open:

- `--describe` also carries `usage` (the host's commands, which `patina help` lists), and
  its `version` is the host's `--version` text, which may hold several lines;
- `PATINA_DISPATCH` holds the chain of hosts dispatched through, and a chain deeper than
  eight is taken for a loop, besides a front-end copy refusing to run as a host;
- `patina which --json` prints its failures as JSON on standard output, with a `kind`,
  and exits 2, as every front-end failure does.

The extension's 0.4.0 is built (branch `feat/vscode-front`): `patina.path` is the
front-end and `patina.hosts` is gone; each folder's host comes from `patina which
--json`; one server per host, `patina --host <id> lsp`; a host that can't run gets the
front-end's message with "Link a build…" (`patina hosts link`); the extension watches
`hosts.toml`, so a link made in a terminal restarts that host's server alone. Its
integration tests run Manifold through a stand-in `patina-manifold` until the real one
ships.

Still to do: patina-manifold's rename and its `patina` binary.

**Goal:** a person types `patina run`, `patina check` or `patina build` in any project and
the right host does it, whichever hosts they have installed. The terminal and the editor
agree on which host that is, because they ask the same program.

## Why

A tester learning from the book has two `patina` commands, the toy's (built from this
repository) and Manifold's (from its installer), and both are called `patina`. Manifold's is
on `PATH`, so for the book's examples he types `target/debug/patina run …`. In VS Code he
has to tell the extension where the toy's binary is (`patina.hosts`), so the editor keeps its
own copy of "which host serves this project", which can drift from what the terminal does.

Neither command is wrong; each carries one host. The problem is that the name `patina`
belongs to whichever host was installed last, instead of to the language.

## What exists (checked 2026-12-16)

- **`patina-cli`** (this repository) is "the patina command for any host". A host binary is
  `patina_cli::main_with(&[&MyHost])`. `main_with` runs what needs no host (`fmt`,
  `--version`), then `choose`s a host: the one `--host <id>` names, else the only one, else
  the first that `claims` a folder named in the arguments. A host implements `HostFactory`
  (`id`, `claims(dir)`, `usage`, `version`, `run(cmd, args)`).
- **The toy** is `main_with(&[&ToyHost])`, binary `patina` (crate `patina-toy`). It claims a
  folder whose `patina.toml` says `host = "toy"`. Commands: `check`, `build`, `run`, `interface
  check`, `lsp`.
- **Manifold** is `main_with(&[&ManifoldHost])`, binary `patina` (patina-manifold, crate
  `patina`). It claims a folder with `mod.toml`. Commands: `build`, `check`, `watch`,
  `publish`, `interface check`, `lsp`. Its installer puts `patina` on `PATH` and bundles the
  SDK beside it.
- **The VS Code extension** (0.2.0) finds each file's project itself (`projects.js`: nearest
  `mod.toml` is Manifold, nearest `patina.toml` is its `host`, or toy if it names none),
  maps host to binary through `patina.hosts`, and runs one language server per binary.
- `choose` looks only at the folder given, not above it, so `patina check scripts/` or a
  script's path finds no host.

So a multi-host command already exists, but only for hosts **linked into one binary**.

## The two ways to finish it

**A. Link more hosts into one binary.** Manifold's release would be
`main_with(&[&ManifoldHost, &ToyHost])`.

- For: no new mechanism, no process hop, no protocol, one version.
- Against: the toy's version is whatever Manifold last released, so a learner's fresh build of
  patina-lang (say, the toy's wider save store) isn't used until a Manifold release. Only
  hosts Manifold chooses to link are reachable; a third party's host (patina-bevy, someone's
  own) can't join without rebuilding Manifold's binary. The language's command would belong to
  one host's release.

**B. A front-end that runs host programs.** `patina` becomes a small program owned by the
core. It works out the project's host and runs that host's own program, `patina-<host>`,
passing the command line through unchanged. This is how `git` finds `git-<name>`, `cargo`
finds `cargo-<name>`, and `rustup` sits in front of the toolchains.

- For: no host is privileged; any host joins by installing `patina-<id>`; each host is
  versioned and updated on its own; the editor asks the same program the terminal uses.
- Against: one more process start per command (milliseconds); a small protocol to keep
  stable; a project file chooses which program runs (bounded below); two renames.

**Recommendation: B.** A is cheaper today, but it is the half-way version: it would be
replaced the first time a host isn't Manifold's to link. B keeps `main_with` exactly as it is
for each host's own program, and puts only routing in the front-end.

## Design

### Programs

| Program | Owner | Is |
|---|---|---|
| `patina` | core (`patina_cli::front::main`, and a binary of `patina-cli` that calls it) | the front-end: routing, `fmt`, `hosts`, `which` |
| `patina-toy` | core (`patina-toy`, binary renamed) | `main_with(&[&ToyHost])`, unchanged |
| `patina-manifold` | patina-manifold (binary renamed) | `main_with(&[&ManifoldHost])`, unchanged |
| `patina-<id>` | anyone | any host, built on `main_with` or not |

Each host program still works on its own (`patina-toy run garden`), which is what tests,
scripts and the editor's fallback use.

### Which host a path belongs to

For the path a command names (a folder or a file; the current folder if none):

1. **`--host <id>` given:** that host. The front-end removes the flag before passing on the
   command line, as `take_host` does now.
2. **Otherwise walk up** from the path to the nearest folder holding a project manifest:
   - a manifest a known host **owns** (Manifold owns `mod.toml`) → that host;
   - `patina.toml` → the host its `[package] host` names. A `patina.toml` with no `host` is an
     error that says to name one (today the toy claims only `host = "toy"`, and the extension's
     "no host means toy" is the one place that guessed; this removes the guess).
   - Both in the same folder: the owned manifest wins (as the extension does today).
3. **Nothing found:** an error naming the folder searched and the manifests looked for.

Hosts that own a manifest file are the known hosts below; `patina.toml` is the core's own
convention, so a host that uses it needs no registration to be found.

### Which program runs a host

For host `<id>`, the first of:

1. a **link**: `patina hosts link <id> <path>` recorded it in the user's patina config
   (`hosts.toml` in the platform config folder; `PATINA_HOME` overrides, for tests). This is
   for development builds: `patina hosts link toy E:\…\patina-lang\target\debug\patina-toy.exe`
   keeps pointing at the latest `cargo build`.
2. a **sibling**: `patina-<id>` in the front-end's own folder. Manifold's installer puts
   `patina` and `patina-manifold` side by side, so nothing needs registering.
3. **`PATH`**: `patina-<id>`, with `PATHEXT` on Windows.

Not found: `this is a project for the "toy" host, and no patina-toy is installed`, with how to
get one (for the toy: `cargo install --path crates/patina-toy`, or `patina hosts link`).

**Known hosts** (for owned manifests) are the linked ones and the siblings. Hosts found only
on `PATH` are reached by id from `patina.toml`; a `PATH`-only host that owns its own manifest
file is linked once. This keeps every command from scanning `PATH`.

Host ids are `[a-z][a-z0-9-]*`, at most 32 characters. Anything else in `host = "…"` is an
error, never a path to run.

### The protocol a host program speaks

Only what the front-end can't avoid:

- **`patina-<id> --describe`** prints one JSON object and exits 0:
  `{ "patina-host": 1, "id": "manifold", "version": "0.1.0-preview.5", "manifests": ["mod.toml"] }`.
  `patina-host` is the protocol's version. `manifests` are the files the host owns (the toy's
  is empty: it is found through `patina.toml`). `main_with` answers this from `HostFactory`,
  which gains `fn manifests(&self) -> &[&str]` (default empty), so a host on `main_with` gets
  it for nothing.
- **Arguments** pass through unchanged, minus `--host`.
- **`PATINA_PROGRAM=patina`** is set, so the host's messages and usage name the command the
  person typed (`patina run`), not `patina-toy run`. `program()` in `patina-cli` reads it
  first.
- **Exit code** is the host's.

Describes are cached (`<cache>/patina/hosts.json`, keyed by the program's path, size and
modified time), so `--describe` runs once per installed or rebuilt host, not per command.

A host whose `patina-host` is newer than the front-end knows is refused with "update patina";
an older one is used if the version is still supported.

### Running the host

- **Unix:** `exec` the host program, so signals, job control and the exit code are the host's.
- **Windows:** start it with the same console and standard streams (a `.cmd` or `.bat` found
  through `PATHEXT` runs through `cmd /c`, with Rust's escaping of its arguments), ignore Ctrl+C in the
  front-end (the console delivers it to both; the host decides), wait, and exit with its code.
  `rustup`'s proxies do the same.
- A host program that resolves to the front-end itself is refused (a copy of `patina` named
  `patina-toy` would otherwise loop); `PATINA_DISPATCH` marks a dispatched run.

### The front-end's own commands

| Command | Does |
|---|---|
| `patina fmt [--check] [paths]` | formats; needs no host (unchanged) |
| `patina --version` | the front-end's version, then each known host's line |
| `patina hosts` | the hosts it can find: id, version, program, how found (link, sibling, `PATH`), manifests |
| `patina hosts link <id> <path>` / `unlink <id>` | record or remove a development build |
| `patina which [<path>] [--json]` | the host for a path, its program, the project folder and the manifest that decided; `--json` for editors |
| `patina help` | front-end usage, then each known host's usage |

Every other command goes to the path's host.

## The editor

The extension stops finding hosts itself:

- **One setting, `patina.path`:** the front-end. `patina.hosts` is removed; `patina hosts link`
  is the one place a development build is named, so the terminal and the editor can't
  disagree. (No compatibility shim: nothing has shipped that depends on it beyond a preview.)
- **Per project folder** it runs `patina which <folder> --json` (cached, and again when a
  manifest is added, removed or changed) and gets the host id and project folder.
- **One language server per host id**, started as `patina --host <id> lsp`, scoped to that
  host's project folders as 0.2.0 does now. The front-end starts the right program, so the
  extension never names `patina-toy` or a binary path.
- **No host for a folder:** the warning carries the front-end's message (which host, how to
  install it) with a button to the editor setup page.
- The preview.5 commands (Check, Run, Build, Watch, Format) run `patina <cmd> <folder>`
  through the front-end. "Update the toy patina" rebuilds the linked toy and restarts its
  server; on first use it offers to `patina hosts link toy` the built binary.
- `patina.server.extraArgs` becomes per host (`{ "manifold": ["--engine", "…"] }`), since an
  argument one host takes makes another refuse to start.

A multiplexing language server (one `patina lsp` that routes each file inside one process) was
considered and left out: it would merge capabilities and fan out workspace requests, for no
gain over one server per host.

## Installing

- **Manifold's installer** installs `patina` (the front-end: a three-line binary in
  patina-manifold that calls `patina_cli::front::main`, so it is built at the same core commit
  as everything else) and `patina-manifold` side by side, puts that
  folder on `PATH`, and leaves the user's links alone. Uninstall removes both.
- **The toy, from this repository:** `cargo install --path crates/patina-cli` (the front-end)
  and `cargo install --path crates/patina-toy`, or `patina hosts link toy <built binary>` when a
  front-end is already installed. The book's getting-started page says this; its commands stay
  `patina run …`.
- Two copies of the front-end (Manifold's and cargo's) route the same way; whichever is first
  on `PATH` runs, and `patina --version` says which.

## Safety

A project file now chooses which program runs, as with `git` and `cargo` subcommands. The
bounds: ids are a short lowercase word, never a path; the program is a link the user made, the
front-end's sibling, or one on `PATH`, which the user already trusts to run; and
`patina which` shows the choice. Opening a folder in the editor runs `patina which` and the
host's language server, exactly what opening it runs today.

## Changes, by repository

1. **patina-lang**:
   - `patina-cli`: a `patina` binary (routing, `hosts`, `which`, the walk-up search, the link
     file, the describe cache, the Unix `exec` and Windows wait);
   - `HostFactory::manifests`, `--describe` and `PATINA_PROGRAM` in `main_with`;
   - `patina-toy`'s binary renamed `patina-toy`, and everything that runs it by name: the
     conformance and reference runners, the fuzz crate, CI, the extension's integration tests,
     and every `cargo run -p patina-toy --bin patina` in the docs;
   - the book (getting started, editor setup), `hosts.md` section 6 (the protocol), `llms.txt`.
2. **patina-manifold**: the binary renamed `patina-manifold`, a `patina` binary calling
   `patina_cli::front::main`, `manifests() = ["mod.toml"]`;
   the release builds and ships both programs; the installers, `verify.sh`, `test-release.sh`
   and the release README.
3. **Extension 0.4.0**: the editor changes above; `projects.js` removed in favour of `which`.
4. **Engine docs**: the scripting pages already say `patina build …`; they need no change
   unless they name the binary's file.

## Tests

- **Routing table** (unit): nested projects, a file inside `scripts/`, the current folder,
  both manifests in one folder, `patina.toml` with no host, a bad id, `--host`, link over
  sibling over `PATH`, nothing found.
- **Dispatch** (integration, with a fake host program that prints its arguments, environment
  and an exit code): arguments and exit code pass through, `PATINA_PROGRAM` is set, `--host` is
  removed, the loop guard holds, the describe cache refreshes when a host is rebuilt.
- **Windows Ctrl+C**: a host that traps Ctrl+C keeps running and decides its exit; the
  front-end returns the host's code.
- **Release**: the installed `patina` builds a mod through `patina-manifold`, and runs a toy
  project when `patina-toy` is linked or on `PATH`.
- **Editor**: the mixed workspace with only `patina.path` set, a link added while VS Code is
  open, and a host missing.

## Decisions for the owner

1. **B (front-end) over A (link the toy into Manifold's binary).** Recommended.
2. **A `patina.toml` must name its host;** no host is an error rather than the toy.
   Recommended, since the core should guess no host.
3. **Remove `patina.hosts` from the extension** in favour of `patina hosts link`. Recommended,
   so there is one place.
4. **Order:** preview.5 ships as built (the editor commands and the toy's wider saves, on
   `patina.hosts`), and this lands as preview.6. Recommended, so the tester gets the commands now.
5. **Later, not in this proposal:** whether Manifold's installer offers the toy host too, so a
   learner using the book through Manifold needs no Rust. It's a few megabytes, and it would make
   the book work with one install; but it ties a teaching host to a game's release, which the
   front-end otherwise avoids.
