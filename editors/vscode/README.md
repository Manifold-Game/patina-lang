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

## Install

The extension isn't on the Marketplace yet. Install it from its `.vsix` file:

```sh
code --install-extension patina-0.1.1.vsix
```

or, in VS Code, open the Extensions view, choose **…** at its top, then
**Install from VSIX…**. Manifold's installer adds the extension for you when VS Code
is installed.

## Settings

| Setting | Default | What it does |
|---|---|---|
| `patina.path` | `patina` | The `patina` binary. A bare name is looked up on your `PATH`; a path may start with `~` or `${workspaceFolder}`. |
| `patina.server.extraArgs` | `[]` | Arguments after `patina lsp`, such as Manifold's `--engine <checkout>`. |
| `patina.trace.server` | `off` | `messages` or `verbose` logs what VS Code and the server say to each other, in the **Patina** output panel. Setting the panel's log level to Trace (the gear in the Output view) logs them too. |

Changing `patina.path` or `patina.server.extraArgs` restarts the server.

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

- **Patina: Restart language server**: stops the server and starts it again, reading
  the settings again. Use it after you rebuild `patina`.

## When something goes wrong

The **Patina** output panel (**View → Output**, then choose Patina) shows what the
server printed. If the server doesn't start, the message says what went wrong. When
your `patina` is older than editor support and has no `lsp` command, the message says
so: update it, or point `patina.path` at one that has `lsp` (`patina --help` lists it).

## Developing the extension

`npm ci` installs the dependencies. Two test suites:

- `npm test` checks the grammar: its unit tests, and every `.pta` script and Patina
  example in the repository tokenized.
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
  (`tests/integration/run.js` has the defaults); when either is missing, that run is
  skipped with a message.
  `node tests/integration/run.js <version>…` picks the VS Code versions.

  A VS Code window opens while the tests run. It uses its own profile and extensions
  folder under `.vscode-test`, with every other extension off, so your own VS Code
  and its settings are untouched.

`build.sh <folder>` (or `build.ps1`) packages the `.vsix`.

## Licence

MIT, © 2026 Manifold Games LLC. The source is in
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/main/editors/vscode).
