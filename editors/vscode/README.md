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

It also has commands and buttons to check, run, build, watch and format a project, and
to update `patina`, so everyday work needs no terminal (see
[Commands and buttons](#commands-and-buttons)).

## Requirements

The extension runs the `patina` command, which it doesn't include. Either one works:

- **The toy's `patina-toy`**, built from [patina-lang](https://github.com/Manifold-Game/patina-lang)
  with `cargo build -p patina-toy` (it is `target/debug/patina-toy`). It checks toy
  projects, the ones the Patina book uses.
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
    "toy": "C:\\src\\patina-lang\\target\\debug\\patina-toy.exe"
}
```

One server runs for each binary, started when the first file it serves opens, and
each sees only its own projects' files. A workspace of one host's projects runs one
server for every Patina file, as before, files in no project included. In a workspace
that uses more than one `patina`, a saved file in no project goes to none: move it
into a project's folder to check it.

The status bar shows which `patina` serves the active file: `Patina: toy`,
`Patina: manifold`, or `Patina: no project`. Its tooltip names the binary and the
project's folder; clicking it opens a menu of the Patina commands, with **Show output**
for the **Patina** output panel. A warning sign means the file has no server (the menu
then starts with an item that opens `patina.hosts`); an error sign, that its server
didn't start.

When `patina.hosts` has no `toy` entry and `patina.path` is Manifold's `patina`
(its `patina --version` names an SDK), toy files aren't sent to Manifold's server,
which can't check them. One notification a session says to set `patina.hosts.toy`,
with buttons to open the setting and the editor setup page. Until then toy files are
coloured but not checked. A project for any other host with no entry of its own is
treated the same way.

## Install

The extension isn't on the Marketplace yet. Install it from its `.vsix` file:

```sh
code --install-extension patina-0.3.0.vsix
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

## Commands and buttons

Each command is in the Command Palette (Ctrl+Shift+P, or Cmd+Shift+P on macOS) as
**Patina: …**. A command on a project works on the project of the active file; with
no project file active, it asks which project when the workspace has more than one.

| Command | What it does |
|---|---|
| **Check project** | `patina check <project>` |
| **Run project** | `patina run <project>`, for toy projects |
| **Run project for N ticks…** | asks how many, then `patina run <project> --ticks <n>` |
| **Build mod** | `patina build <mod>`, for Manifold mods |
| **Watch mod** | `patina watch <mod>`, for Manifold mods, in a terminal that stays open and rebuilds the mod each time you save; Ctrl+C in it, or its trash can, stops it |
| **Format project** | `patina fmt <project>`: every script in it (format on save does one file) |
| **Update the toy patina** | pulls and rebuilds patina-lang, then restarts the toy's language server (below) |
| **Update Manifold's patina** | runs Manifold's installer again, then restarts Manifold's language server (below) |
| **Restart language server** | stops every server and starts them again, reading the settings again |
| **Show output** | opens the **Patina** output panel |

A command runs the `patina` the language server for that project uses (`patina.hosts`
for its host, else `patina.path`), without `patina.server.extraArgs`, which is for
`patina lsp` alone. Its output goes to a terminal.

**Buttons.** A `.pta` file's editor title has two: a check mark for **Check project**,
and a play button for **Run project** on a toy project's file, or a package for
**Build mod** on a mod's. The other commands are in the editor's **…** menu, and in the
Explorer's right-click menu on a project's folder and on a `.pta` file. Clicking
`Patina: toy` or `Patina: manifold` in the status bar opens a menu of them all.

**Tasks.** Each command runs a task of type `patina`, so the commands are also under
**Terminal → Run Task…**, where check and build are build tasks (**Run Build Task**,
Ctrl+Shift+B). A `tasks.json` can name one:

```json
{
    "label": "check my mod",
    "type": "patina",
    "action": "check",
    "project": "mods/my-mod"
}
```

`action` is `check`, `run`, `build`, `watch`, `fmt`, `update-toy` or
`update-manifold`. `project` is the project's folder, from the workspace folder or
absolute; without it, the task uses the active file's project. `ticks` sets `run`'s
`--ticks`.

**Keyboard shortcuts.** Bind any command in **Preferences: Open Keyboard Shortcuts**
(search for "Patina"), or in `keybindings.json`:

```json
{ "key": "ctrl+alt+c", "command": "patina.check" },
{ "key": "ctrl+alt+r", "command": "patina.run" }
```

**Problems.** Check, build and run put each error they print in the **Problems** panel,
with the source `patina task`, so they don't mix with the language server's (source
`patina`): a file you have open can show the same error from both. Each run of a Patina
task replaces the errors of the one before. The `$patina` and `$patina-manifold`
problem matchers read the two forms the builds print; the extension's tasks use both,
and a shell task in `tasks.json` can name them.

**Update the toy patina** finds your patina-lang checkout from the toy's `patina-toy`
(`patina.hosts.toy`, else `patina.path`): the nearest folder above the binary with a
`Cargo.toml` and a `.git`, which must hold `crates/patina-toy`. If there is none, it
says so, with a button to the setting. It then runs, in that folder,
`git pull --ff-only` and `cargo build -p patina-toy --bin patina-toy`. A pull that local
changes block fails, says so, and builds nothing; nothing is ever forced or reset.
While cargo builds, the toy's language server stops (Windows can't replace a program
that is running) and when the build ends it starts again: with the new `patina-toy`, or,
if the build failed, the one it had.

**Update Manifold's patina** runs Manifold's installer in a terminal:
`powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://docs.manifold.quest/patina/install.ps1 | iex"`
on Windows, and `curl -fsSL https://docs.manifold.quest/patina/install.sh | sh` on
Linux and macOS. Manifold's language server stops while it runs and starts again when
it is done. If there was no Manifold `patina` before, the installer put its folder on
your `PATH`, which VS Code reads only when it starts: it then says to restart VS Code.

## When something goes wrong

The **Patina** output panel (**View → Output**, then choose Patina) shows what the
server printed. If the server doesn't start, the message says what went wrong. When
your `patina` is older than editor support and has no `lsp` command, the message says
so: update it, or point `patina.path` at one that has `lsp` (`patina --help` lists it).

## Developing the extension

`npm ci` installs the dependencies. Two test suites:

- `npm test` checks the grammar (its unit tests, and every `.pta` script and Patina
  example in the repository tokenized) and runs the unit tests of `projects.js`, which
  finds a file's host, and of `actions.js`: each command's command line on each host,
  finding the toy's checkout, the installer's command line, and which menus show
  which command.
- `npm run test:integration` runs the extension inside a real VS Code. It downloads
  VS Code into `.vscode-test` (git-ignored), once per version: the oldest version
  `engines.vscode` allows, and the latest stable. For each it opens a copy of the
  toy's counter project with `patina.path` set to the toy's `patina-toy`, and checks that
  the extension starts the server with no error shown, that a misspelt name gets its
  diagnostic (P0208), that hover and formatting answer, that `patina.trace.server`
  traces, and that a missing `patina`, one with no `lsp`, and one that refuses its
  arguments each get the right message. Build the toy's `patina-toy` first, with
  `cargo build -p patina-toy` from the repository root, or point
  `PATINA_BIN` at one. The same tests run against a Manifold mod with a Manifold
  release's `patina` when `PATINA_MANIFOLD_BIN` names it (`tests/integration/run.js`
  has the default); the mod is a minimal one the runner makes, unless
  `PATINA_MANIFOLD_MOD` names another. With both, two more runs open a
  workspace of the mod and the counter, with `patina.path` set to Manifold's
  `patina`: with `patina.hosts.toy` set, each file is checked by its own host's server
  and no other, two clients run, hover answers in both, and changing `patina.hosts`
  restarts the toy's client alone; without it, the toy's files go to no server and one
  notification says to set it. Two more runs test the commands and tasks, on the counter
  and on the mod: the commands are registered, the buttons follow the active file's
  host, check fails with a Problems entry and then passes, format formats, run prints
  its ticks (the toy) and isn't offered (Manifold), build and watch run (Manifold), and
  the status bar's menu lists them. On the toy, **Update the toy patina** runs against a
  throwaway git repository in the system's temporary folder with a fake cargo, never
  against patina-lang: it pulls, builds and restarts the toy's server, stops on a pull
  that local changes block, and refuses a `patina` in no checkout. When Manifold's
  `patina` is missing, its runs are skipped with a message.
  `node tests/integration/run.js <version>…` picks the VS Code versions, and
  `PATINA_TEST_ONLY=mixed,mixed-unset` (any of `toy`, `manifold`, `mixed`,
  `mixed-unset`, `toy-commands`, `manifold-commands`) the runs.

  A VS Code window opens while the tests run. It uses its own profile and extensions
  folder under `.vscode-test`, with every other extension off, so your own VS Code
  and its settings are untouched.

`build.sh <folder>` (or `build.ps1`) packages the `.vsix`.

## Licence

MIT, © 2026 Manifold Games LLC. The source is in
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/main/editors/vscode).
