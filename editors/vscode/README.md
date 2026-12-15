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
code --install-extension patina-0.1.0.vsix
```

or, in VS Code, open the Extensions view, choose **…** at its top, then
**Install from VSIX…**. Manifold's installer adds the extension for you when VS Code
is installed.

## Settings

| Setting | Default | What it does |
|---|---|---|
| `patina.path` | `patina` | The `patina` binary. A bare name is looked up on your `PATH`; a path may start with `~` or `${workspaceFolder}`. |
| `patina.server.extraArgs` | `[]` | Arguments after `patina lsp`, such as Manifold's `--engine <checkout>`. |
| `patina.trace.server` | `off` | `messages` or `verbose` logs what VS Code and the server say to each other, in the **Patina** output panel. |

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
server printed. If the server stops straight away, your `patina` may be older than
editor support and have no `lsp` command: run `patina --help`, and update it if `lsp`
isn't in the list it prints.

## Licence

MIT, © 2026 Manifold Games LLC. The source is in
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/main/editors/vscode).
