# Patina for Visual Studio Code

Support for [Patina](https://patinalang.org), a scripting language for games, in
Visual Studio Code. It colours `.pta` files, and it starts Patina's language server
for each project's host, which gives you:

- errors as you type, and the full check when you pause;
- quick fixes for the mistakes the compiler knows how to fix;
- completion and signature help;
- hover, with a name's type and its documentation comment;
- go to definition, into your own scripts, a dependency or the host's prelude;
- rename;
- formatting, the same as `patina fmt`.

It also has commands and buttons to make a new project, to check, run, build, watch and
format one, and to update `patina`, so everyday work needs no terminal (see
[Commands and buttons](#commands-and-buttons)).

## Requirements

The extension runs the `patina` command, which it doesn't include. `patina` is the
front-end: for each project it finds the host the project is for, and runs that host's
own program, `patina-<host>`. You need `patina` and the program of each host you use:

- **The toy**, the host the Patina book uses: from a
  [patina-lang](https://github.com/Manifold-Game/patina-lang) checkout,
  `cargo install --path crates/patina-cli` and `cargo install --path crates/patina-toy`
  install `patina` and `patina-toy`.
- **Manifold**, for Manifold mods: Manifold's installer puts `patina` and
  `patina-manifold` side by side, and that folder on your `PATH`. See
  [Manifold's documentation](https://docs.manifold.quest/).

The extension finds `patina` on your `PATH`, or where `patina.path` says. It is the one
setting: `patina` decides which program serves each project, the same way in VS Code as
in a terminal. `patina which <folder>` shows what it decides.

### A development build of a host

To use a host you build yourself, such as the toy from your patina-lang checkout, link
it once, in a terminal:

```sh
patina hosts link toy C:\src\patina-lang\target\debug\patina-toy.exe
```

From then on, `patina` and the editor both run that file, whatever `cargo build` last
wrote there; `patina hosts unlink toy` removes the link, and `patina hosts` lists every
host `patina` can find and how. The extension notices a link made while VS Code is open
and restarts only that host's server. If a project's host isn't installed, its warning
has a **Link a build…** button that does the same, from a file you pick.

## Install

The extension isn't on the Marketplace yet. Install it from its `.vsix` file:

```sh
code --install-extension patina-0.5.0.vsix
```

or, in VS Code, open the Extensions view, choose **…** at its top, then
**Install from VSIX…**. Manifold's installer adds the extension for you when VS Code
is installed.

## Hosts, servers and the status bar

For each project folder in the workspace (a folder with a `patina.toml` or a
`mod.toml`), and each open file's folder, the extension asks `patina which <folder>
--json` which host serves it, which program runs that host, and where the project is.
It asks again when a `patina.toml` or `mod.toml` is added, changed or removed, when the
links change, and when you run **Patina: Restart language server**.

One server runs for each host, `patina --host <host> lsp`, started when the first file
of that host's projects opens, and each sees only its own host's files. A workspace of
one host's projects runs one server for every Patina file, files in no project
included. In a workspace whose projects have more than one host, a saved file in no
project goes to none: move it into a project's folder to check it.

The status bar shows the active file's host: `Patina: toy`, `Patina: manifold`, or
`Patina: no project`. Its tooltip says:

- **Host**: the host the project is for;
- **Program**: the host's program, and how `patina` found it: *linked with `patina
  hosts link`*, *beside patina* (installed in the same folder), or *on the PATH*;
- **Project**: the project's folder;
- **Server**: the command it runs, and whether it is running.

Clicking it opens a menu of the Patina commands, with **Show output** for the
**Patina** output panel. A warning sign means the file has no server, and the tooltip
says why; an error sign, that its server didn't start.

## When something goes wrong

The extension shows what `patina` said, with buttons to fix it, once a session for
each host:

- **A project's host isn't installed** (`this is a project for the "toy" host, and no
  patina-toy is installed`): its files are coloured but not checked. **Link a build…**
  picks a built `patina-toy` and links it, which starts its server and leaves the other
  hosts' running; **Open editor setup** says how to install it.
- **A link names a file that is gone**, or a program that doesn't answer as a host:
  the same buttons.
- **A `patina.toml` names no host**, or a host that isn't one: a button opens the file.
  Add `host = "toy"` under `[package]`.
- **No `patina` was found**, or the one found is from before the front-end (it doesn't
  know `patina which`, as Manifold's preview.5 `patina` doesn't): nothing is checked.
  **How to install patina** opens the instructions, and **Open settings** the
  `patina.path` setting.

If a server doesn't start, the message says what it printed, and the **Patina** output
panel (**View → Output**, then choose Patina) has the rest, with each answer `patina
which` gave.

## Settings

| Setting | Default | What it does |
|---|---|---|
| `patina.path` | `patina` | The `patina` front-end. A bare name is looked up on your `PATH`; a path may start with `~` or `${workspaceFolder}`. |
| `patina.server.extraArgs` | `{}` | Arguments after `lsp` for a host's server, by host: `{ "manifold": ["--engine", "C:/src/manifold"] }`. A host with no entry gets none. |
| `patina.trace.server` | `off` | `messages` or `verbose` logs what VS Code and the server say to each other, in the **Patina** output panel. Setting the panel's log level to Trace (the gear in the Output view) logs them too. |

Changing `patina.path` asks `patina` again and restarts every server; changing
`patina.server.extraArgs` restarts the servers whose arguments changed, and no other.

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
| **New project…** | `patina new <folder> --host <id>`: the host picked from those `patina hosts --json` lists that make projects (no pick when there is one), the folder from a save dialog; then the folder opened here, in a new window, or added to the workspace, with its first script shown |
| **Check project** | `patina check <project>` |
| **Run project** | `patina run <project>`, for toy projects |
| **Run project for N ticks…** | asks how many, then `patina run <project> --ticks <n>` |
| **Build mod** | `patina build <mod>`, for Manifold mods |
| **Watch mod** | `patina watch <mod>`, for Manifold mods, in a terminal that stays open and rebuilds the mod each time you save; Ctrl+C in it, or its trash can, stops it |
| **Format project** | `patina fmt <project>`: every script in it (format on save does one file) |
| **Update the toy patina** | pulls and rebuilds patina-lang, then restarts the toy's language server (below) |
| **Update Manifold's patina** | runs Manifold's installer again, then restarts Manifold's language server (below) |
| **Restart language server** | stops every server and starts them again, asking `patina` again |
| **Show output** | opens the **Patina** output panel |

Each command runs `patina` itself, as you would in a terminal, and `patina` runs the
project's host. `patina.server.extraArgs` is for the language server alone. The output
goes to a terminal.

**New project.** The command is also the Explorer's **New Patina Project** in a window
with no folder open, and in the status bar's menu. A host makes projects when a line of
its usage starts with `new` (docs/hosts.md, section 6). If `patina` finds no host, none
that makes projects, or is too old to list them (`patina hosts --json`), it says so with
the same buttons as the other messages. A project opened in this window or a new one
shows its script once the extension starts there.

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
task replaces the errors of the one before. Each host prints its own form, read by its
own problem matcher: `$patina` for the toy's one-line form, `$patina-manifold` for
Manifold's; a task on another host's project uses both, and a shell task in
`tasks.json` can name them.

**Update the toy patina** asks `patina` where the toy's program is (`patina --host toy
which`), and finds the patina-lang checkout it was built in: the nearest folder above
it with a `Cargo.toml` and a `.git`, which must hold `crates/patina-toy`. If there is
none (a toy installed with `cargo install`, say), it says so, with **Link a build…**. It
then runs, in that folder, `git pull --ff-only` and
`cargo build -p patina-toy --bin patina-toy`; `patina` itself needs no rebuild. A pull
that local changes block fails, says so, and builds nothing; nothing is ever forced or
reset. While cargo builds, the toy's language server stops (Windows can't replace a
program that is running) and when the build ends it starts again: with the new
`patina-toy`, or, if the build failed, the one it had. If `patina` runs a toy that isn't
the build it just made, and isn't linked, it offers to link the build
(`patina hosts link toy <checkout>/target/debug/patina-toy`).

**Update Manifold's patina** runs Manifold's installer in a terminal:
`powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://docs.manifold.quest/patina/install.ps1 | iex"`
on Windows, and `curl -fsSL https://docs.manifold.quest/patina/install.sh | sh` on
Linux and macOS. Manifold's language server stops while it runs and starts again when
it is done. If there was no `patina` before, the installer put its folder on your
`PATH`, which VS Code reads only when it starts: it then says to restart VS Code.

## Developing the extension

`npm ci` installs the dependencies. Two test suites:

- `npm test` checks the grammar (its unit tests, and every `.pta` script and Patina
  example in the repository tokenized) and runs the unit tests of `front.js`, which
  runs `patina` and reads `patina which --json`'s and `patina hosts --json`'s answers
  and failures and `patina new`'s, and of
  `actions.js`: each command's command line, each host's problem matcher, finding the
  toy's checkout and when to offer to link its build, the installer's command line, and
  which menus show which command.
- `npm run test:integration` runs the extension inside a real VS Code. It downloads
  VS Code into `.vscode-test` (git-ignored), once per version: the oldest version
  `engines.vscode` allows, and the latest stable. Build the front-end and the toy first,
  `cargo build -p patina-cli -p patina-toy` from the repository root (or point
  `PATINA_FRONT_BIN` and `PATINA_BIN` at them). Each run gets a scratch bin folder
  holding `patina` and the host programs beside it, and its own `PATINA_HOME`, so your
  own links are never read or changed, and the folders on your `PATH` that hold a
  `patina` program are left out of it. The runs (`PATINA_TEST_ONLY=<name>,…` picks
  some):
  - `toy` and `manifold`: a counter project, or a minimal mod (`PATINA_MANIFOLD_MOD`
    names another), with its host beside `patina`: one server, `patina --host <id>
    lsp`, with no error; the status tooltip; a misspelt name's diagnostic (P0208);
    hover, formatting and tracing; and the messages for no front-end, one from before
    the front-end, and a server that refuses its arguments.
  - `mixed`: the mod and the counter in one workspace with both hosts beside `patina`
    and no other setting: each file goes to its own host's server and no other, hover
    answers in both, a file in no project goes to neither, a terminal's
    `patina hosts link toy` restarts the toy's server alone, and the restart command
    restarts both.
  - `toy-not-installed`: the same with no `patina-toy`: one warning, with **Link a
    build…**, which links the picked build and starts the toy's server without
    restarting Manifold's.
  - `no-front-end`: `patina.path` names no file: the install message, its button, and
    the server once `patina.path` is set.
  - `new-project` and `new-project-two`: **New project…** in a workspace with no
    project, with the toy beside `patina`, and in the second with `patina-other` too, a
    stand-in host the runner writes: with one host no pick, the project made, added to
    the workspace, its script shown and checked by the toy's server; a new window
    opened with the script left for it; a folder that holds files refused in the host's
    words; with two, the quick pick, and the host picked makes the project.
  - `toy-commands` and `manifold-commands`: the commands, buttons, menus and tasks on
    each host. On the toy, **Update the toy patina** runs against a throwaway git
    repository in the system's temporary folder with a fake cargo, never against
    patina-lang: it pulls, builds and restarts the toy's server, stops on a pull that
    local changes block, refuses a toy in no checkout, and offers to link its build.

  Manifold's host is a `patina-manifold` the runner writes: with `PATINA_MANIFOLD_BIN`
  set, a wrapper of that real `patina-manifold`; else a stand-in that answers
  `--describe` as Manifold and passes every other command to a Manifold release's own
  `patina` (`PATINA_MANIFOLD_PREVIEW`; `tests/integration/run.js` has the default).
  Without either, the runs that need Manifold are skipped with a message.
  `node tests/integration/run.js <version>…` picks the VS Code versions.

  A VS Code window opens while the tests run. It uses its own profile and extensions
  folder under `.vscode-test`, with every other extension off, so your own VS Code
  and its settings are untouched.

`build.sh <folder>` (or `build.ps1`) packages the `.vsix`.

## Licence

MIT, © 2026 Manifold Games LLC. The source is in
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/main/editors/vscode).
