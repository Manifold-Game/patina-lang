# Patina for Visual Studio Code

Support for [Patina](https://patinalang.org), a scripting language for games, in
Visual Studio Code. It colours `.pta` files, and it starts Patina's language server,
`patina lsp`, which gives you:

- errors as you type, and the full check when you pause;
- quick fixes for the mistakes the compiler knows how to fix;
- completion and signature help;
- hover, with a name's type and its documentation comment;
- go to definition, into your own scripts, a dependency or the host's prelude;
- rename;
- formatting, the same as `patina fmt`.

## Requirements

The extension runs the `patina` command, which it doesn't include. Either one works:

- **The core's `patina`**, built from [patina-lang](https://github.com/Manifold-Game/patina-lang)
  with `cargo build -p patina-toy`. It checks toy projects, the ones the Patina book uses.
- **Manifold's `patina`**, which Manifold's installer puts on your computer. It checks
  Manifold mods. See [Manifold's documentation](https://docs.manifold.quest/).

Put the binary on your `PATH`, or set `patina.path` to it. If the extension can't
find it, it says so and links to the
[editor setup page](https://patinalang.org/book/editor-setup.html).

A file is checked with its project: the nearest folder above it with a
`patina.toml` (the core's `patina`) or a `mod.toml` (Manifold's).

## A workspace with more than one host

A workspace can hold a Manifold mod beside a toy project from the Patina book. The
extension runs the right `patina` for each file: the nearest folder above it with a
`mod.toml` makes it a Manifold file, and the nearest with a `patina.toml` makes it a
file of the host that `patina.toml`'s `host = "…"` names (the toy when it names
none). `patina.hosts` maps each host to its binary; a host with no entry, and an
untitled file, use `patina.path`. For a workspace of mods and toy projects, with
Manifold's `patina` on your `PATH`:

```json
"patina.hosts": {
    "toy": "C:\\src\\patina-lang\\target\\debug\\patina.exe"
}
```

One server runs for each binary, started when the first file it serves opens, and
each sees only its own projects' files. A workspace of one host's projects runs one
server for every Patina file, as before, files in no project included. In a workspace
that uses more than one `patina`, a saved file in no project goes to none: move it
into a project's folder to check it.

The status bar shows which `patina` serves the active file: `Patina: toy`,
`Patina: manifold`, or `Patina: no project`. Its tooltip names the binary and the
project's folder; clicking it opens the **Patina** output panel. A warning sign means
the file has no server (clicking it opens `patina.hosts`); an error sign, that its
server didn't start.

When `patina.hosts` has no `toy` entry and `patina.path` is Manifold's `patina`
(its `patina --version` names an SDK), toy files aren't sent to Manifold's server,
which can't check them. One notification a session says to set `patina.hosts.toy`,
with buttons to open the setting and the editor setup page. Until then toy files are
coloured but not checked. A project for any other host with no entry of its own is
treated the same way.

## Install

The extension isn't on the Marketplace yet. Install it from its `.vsix` file:

```sh
code --install-extension patina-0.2.0.vsix
```

or, in VS Code, open the Extensions view, choose **…** at its top, then
**Install from VSIX…**. Manifold's installer adds the extension for you when VS Code
is installed.

## Settings

| Setting | Default | What it does |
|---|---|---|
| `patina.path` | `patina` | The `patina` binary, for Manifold mods, files in no project, and every host `patina.hosts` doesn't name. A bare name is looked up on your `PATH`; a path may start with `~` or `${workspaceFolder}`. |
| `patina.hosts` | `{}` | The `patina` for each host's projects, by host (`toy`, `manifold`, or another host's name). Paths are read as `patina.path` reads them. |
| `patina.server.extraArgs` | `[]` | Arguments after `patina lsp` for the `patina.path` server, such as Manifold's `--engine <checkout>`. A `patina.hosts` server gets none. |
| `patina.trace.server` | `off` | `messages` or `verbose` logs what VS Code and the server say to each other, in the **Patina** output panel. Setting the panel's log level to Trace (the gear in the Output view) logs them too. |

Changing `patina.path`, `patina.hosts` or `patina.server.extraArgs` restarts the
servers whose command changed, and no other.

## Format on save

Formatting comes from the server. To format each file when you save it, add this to
your `settings.json` (**Preferences: Open User Settings (JSON)**):

```json
"[patina]": {
    "editor.formatOnSave": true,
    "editor.defaultFormatter": "manifoldgames.patina"
}
```

**Format Document** (Shift+Alt+F on Windows and Linux, Shift+Option+F on macOS)
formats the file once. A file with a syntax error is left as it is.

## Commands

- **Patina: Restart language server**: stops every server and starts them again,
  reading the settings again. Use it after you rebuild `patina`.

## When something goes wrong

The **Patina** output panel (**View → Output**, then choose Patina) shows what the
server printed. If the server doesn't start, the message says what went wrong. When
your `patina` is older than editor support and has no `lsp` command, the message says
so: update it, or point `patina.path` at one that has `lsp` (`patina --help` lists it).

## Developing the extension

`npm ci` installs the dependencies. Two test suites:

- `npm test` checks the grammar (its unit tests, and every `.pta` script and Patina
  example in the repository tokenized) and runs the unit tests of `projects.js`, which
  finds a file's host.
- `npm run test:integration` runs the extension inside a real VS Code. It downloads
  VS Code into `.vscode-test` (git-ignored), once per version: the oldest version
  `engines.vscode` allows, and the latest stable. For each it opens a copy of the
  toy's counter project with `patina.path` set to the toy's `patina`, and checks that
  the extension starts the server with no error shown, that a misspelt name gets its
  diagnostic (P0208), that hover and formatting answer, that `patina.trace.server`
  traces, and that a missing `patina`, one with no `lsp`, and one that refuses its
  arguments each get the right message. Build the toy's `patina` first, with
  `cargo build -p patina-toy --bin patina` from the repository root, or point
  `PATINA_BIN` at one. The same tests run against a Manifold mod with a Manifold
  release's `patina` when `PATINA_MANIFOLD_BIN` and `PATINA_MANIFOLD_MOD` name them
  (`tests/integration/run.js` has the defaults). With both, two more runs open a
  workspace of the mod and the counter, with `patina.path` set to Manifold's
  `patina`: with `patina.hosts.toy` set, each file is checked by its own host's server
  and no other, two clients run, hover answers in both, and changing `patina.hosts`
  restarts the toy's client alone; without it, the toy's files go to no server and one
  notification says to set it. When either is missing, those runs are skipped with a
  message. `node tests/integration/run.js <version>…` picks the VS Code versions, and
  `PATINA_TEST_ONLY=mixed,mixed-unset` (any of `toy`, `manifold`, `mixed`,
  `mixed-unset`) the runs.

  A VS Code window opens while the tests run. It uses its own profile and extensions
  folder under `.vscode-test`, with every other extension off, so your own VS Code
  and its settings are untouched.

`build.sh <folder>` (or `build.ps1`) packages the `.vsix`.

## Licence

MIT, © 2026 Manifold Games LLC. The source is in
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/main/editors/vscode).
