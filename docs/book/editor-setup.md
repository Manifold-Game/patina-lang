# Editor setup

This chapter sets up your editor for Patina. Once it is set up, your editor shows
mistakes as you type, offers to fix them, completes names, and formats a file the way
`patina fmt` does. Visual Studio Code has an extension. Other editors connect to the
same language server with a few lines of settings.

## What you get

Every editor below talks to the same program: `patina lsp`, Patina's language server.
It speaks the Language Server Protocol, the standard way editors ask a compiler about
code. It gives you:

| Feature | What you see |
|---|---|
| Errors as you type | each edit is checked at once; the full check follows when you pause |
| Quick fixes | a one-step fix for each mistake the compiler knows how to fix, such as ``use `div` `` |
| Completion | members after `.`, enum cases after a bare `.`, asset keys after `@`, events after `on`, and names in scope |
| Signature help | a function's parameters as you type `(` and `,` |
| Hover | the type of what is under the cursor; for a name, its declaration and documentation comment |
| Go to definition | into your own scripts, a dependency's files, or the host's prelude |
| Rename | a unit, a unit's var or a unit's function, everywhere the mod names it |
| Formatting | the same layout as `patina fmt` |

A file is checked with its project, so a name declared in one script is known in
the others. The server finds the project by walking up from the file's folder to the
nearest `patina.toml` (or a Manifold mod's `mod.toml`), and checks the project's
scripts under `scripts/`, as `patina check` does. It reads each file you have open from
your editor, saved or not. A `.pta` file outside any project is checked for its syntax
alone.

## Which `patina` to use

The language server is a command of each host's program, and both have one:

- **The toy's program, `patina-toy`**, which this book uses. It checks toy projects:
  folders with a `patina.toml`. You build it from the patina-lang repository, as
  [Getting started](getting-started.md#build-the-toolchain-from-source) shows. The
  binary is `~/.cargo/bin/patina-toy` once installed, or `target/debug/patina-toy`
  (`patina-toy.exe` on Windows) in your checkout.
- **Manifold's `patina`**, for Manifold mods: folders with a `mod.toml`. Manifold's
  installer puts it on your computer. See
  [Manifold's documentation](https://docs.manifold.quest/).

Check that yours has the server. Run it with no arguments, and `lsp` is among the
commands it lists:

```text
$ patina-toy
usage: patina-toy fmt [--check] [paths]
       patina-toy --version
       patina-toy check [<dir>]
       patina-toy build [<dir>]
       patina-toy run [<dir>] [<entry>] [--ticks <n>] [--fresh] [--fire "<tick> <event> <values>"]
       patina-toy interface check <file> [--mod <id>]
       patina-toy lsp
```

A `patina` built before editor support has no `lsp` command. Pull the repository and
build it again.

Your editor starts `patina` itself, so it has to find it. Either put the folder that
holds it on your `PATH`, or give your editor the binary's full path, as each section
below shows.

## Visual Studio Code

### Install the extension

The Patina extension isn't on the Visual Studio Marketplace yet. You install it from
its file, `patina-0.3.0.vsix`. Manifold's installer adds it for you when VS Code is on
your computer. To build the file yourself from a patina-lang checkout, you need
[Node.js](https://nodejs.org/):

```sh
editors/vscode/build.sh target/vscode
```

On Windows, in PowerShell, run `editors\vscode\build.ps1 target\vscode` instead. The
script prints the path of the `.vsix` it wrote.

Install it from a terminal:

```sh
code --install-extension patina-0.3.0.vsix
```

Or, in VS Code, open the Extensions view (Ctrl+Shift+X, or Cmd+Shift+X on macOS),
choose **…** at the top of the view, then **Install from VSIX…**, and pick the file.

Open a `.pta` file. It is coloured, and after a moment its mistakes are underlined.
Hover over an underline to read the error, and choose the light bulb to apply a fix.

### Point it at `patina`

The extension runs `patina lsp`, finding `patina` on your `PATH`. If it isn't there,
the extension says so, with a link to this page. Set `patina.path` to the binary
instead: open the settings (Ctrl+, or Cmd+, on macOS), search for `patina.path`, and
enter the full path, such as `C:\src\patina-lang\target\debug\patina-toy.exe`. The
extension restarts the server when you change it.

After you rebuild `patina` yourself, run **Patina: Restart language server** from the
Command Palette (Ctrl+Shift+P, or Cmd+Shift+P on macOS) to start the new one.
**Patina: Update the toy patina** pulls, rebuilds and restarts it for you; see
[Commands and buttons](#commands-and-buttons).

### A workspace with more than one host

A workspace can hold projects for different hosts, such as a Manifold mod beside a
toy project from this book. Each needs its own host's `patina`, so the extension
starts one for each. It finds a file's host the way the server finds its project:
the nearest folder above the file with a `mod.toml` is a Manifold mod, and the
nearest with a `patina.toml` is a project for the host its `host = "…"` line names,
or the toy when it names none.

`patina.hosts` names the binary for each host. A host with no entry uses
`patina.path`, and so does an untitled file. Manifold's installer puts its
`patina` on your `PATH`, so for a workspace of mods and toy projects you set the
toy's alone. Open your settings as JSON and add:

```json
"patina.hosts": {
    "toy": "C:\\src\\patina-lang\\target\\debug\\patina-toy.exe"
}
```

JSON writes each backslash twice. In the Settings editor (search for `patina.hosts`,
then **Add Item**), the item is `toy` and the value is the path as you'd type it
anywhere else, with one backslash between folders:
`C:\src\patina-lang\target\debug\patina-toy.exe`. Forward slashes work too.

Each `patina` starts when you open the first file it serves, and checks only its own
host's projects: the mod's files go to Manifold's, the toy project's to the toy's.
Changing `patina.hosts` restarts only the server whose binary changed, and **Patina:
Restart language server** restarts them all.

A saved `.pta` file in no project goes to the `patina.path` server while that one
serves every project in the workspace, as before. In a workspace that uses more than
one `patina`, it goes to none: move it into a project's folder to check it.

The status bar shows which `patina` serves the file you are editing: `Patina: toy`
for a toy project's file, `Patina: manifold` for a mod's, and `Patina: no project`
for a file in no project. Hover over it to see the binary and the project's folder;
click it for a menu of the Patina commands, with **Show output** for the **Patina**
output panel. A warning sign beside it means the file has no server (the menu then
starts with an item that opens `patina.hosts`), and an error sign means its server
didn't start.

If `patina.hosts` has no `toy` entry and `patina.path` is Manifold's `patina`, the
extension doesn't send toy files to Manifold's server, which can't check them. It
says once, when you open the first toy file, that toy projects need the toy's
`patina`, with buttons to open the setting and this page. Until you set
`patina.hosts.toy`, toy files are coloured, but have no errors, completion or
formatting. A project for any other host with no entry of its own is treated the same
way.

### Commands and buttons

You can check, run, build and format a project without typing `patina` in a terminal.
Each command is in the Command Palette as **Patina: …**, and works on the project of
the file you are editing. With no project file open, it asks which project when the
workspace has more than one.

| Command | What it does |
|---|---|
| **Check project** | `patina check` on the project |
| **Run project** | `patina run` on a toy project |
| **Run project for N ticks…** | asks how many, then `patina run --ticks <n>` |
| **Build mod** | `patina build` on a Manifold mod |
| **Watch mod** | `patina watch` on a Manifold mod: it rebuilds the mod each time you save, in a terminal that stays open until you press Ctrl+C in it or close it |
| **Format project** | `patina fmt` on every script in the project |
| **Update the toy patina** | pulls and rebuilds your patina-lang checkout, then restarts the toy's language server |
| **Update Manifold's patina** | runs Manifold's installer again, then restarts Manifold's language server |
| **Restart language server** | starts every server again, reading the settings again |
| **Show output** | opens the **Patina** output panel |

Each command runs the same `patina` as the language server for that project, and
shows its output in a terminal.

A `.pta` file's editor title has two buttons: a check mark for **Check project**, and
a play button for **Run project** in a toy project, or a package for **Build mod** in a
mod. The other commands are in the editor's **…** menu, and in the Explorer when you
right-click a project's folder or a `.pta` file. Clicking `Patina: toy` or
`Patina: manifold` in the status bar opens a menu of them all.

Check, build and run put each error in the **Problems** panel. Their entries say
`patina task`, and the language server's say `patina`, so a file you have open can
list the same error twice, once from each. The next check, build or run replaces the
entries of the last.

The commands are tasks too, of type `patina`: **Terminal → Run Task…** lists them, and
**Run Build Task** (Ctrl+Shift+B, or Cmd+Shift+B on macOS) offers check and build. To
give one a key, open **Preferences: Open Keyboard Shortcuts**, search for "Patina",
and bind the command, or add it to `keybindings.json`:

```json
{ "key": "ctrl+alt+c", "command": "patina.check" }
```

A `tasks.json` can name a task, for a project that isn't the active file's:

```json
{
    "label": "check my mod",
    "type": "patina",
    "action": "check",
    "project": "mods/my-mod"
}
```

`action` is `check`, `run`, `build`, `watch`, `fmt`, `update-toy` or
`update-manifold`; `project` is the project's folder, from the workspace folder;
`ticks` sets how many ticks `run` runs.

#### Updating `patina`

**Patina: Update the toy patina** finds your patina-lang checkout from the toy's
`patina-toy` (`patina.hosts.toy`, or `patina.path`): the nearest folder above the binary
with a `Cargo.toml` and a `.git`. In it, it runs `git pull --ff-only`, then
`cargo build -p patina-toy --bin patina-toy`. The toy's language server stops while cargo
builds and starts again when it is done. If you have local changes that stop the pull,
it says so and builds nothing: commit or stash them and run it again. It never forces
a pull. If the binary isn't in a checkout, it says so, with a button to the setting.

**Patina: Update Manifold's patina** runs Manifold's installer again in a terminal.
On Windows that is:

```text
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://docs.manifold.quest/patina/install.ps1 | iex"
```

and on Linux and macOS:

```sh
curl -fsSL https://docs.manifold.quest/patina/install.sh | sh
```

When it is done, Manifold's language server starts again with the new `patina`. The
first time you install it, the installer adds its folder to your `PATH`, which VS Code
reads only when it starts, so the extension asks you to restart VS Code.

### Format on save

To format each file when you save it, open your settings as JSON (**Preferences: Open
User Settings (JSON)** in the Command Palette) and add:

```json
"[patina]": {
    "editor.formatOnSave": true,
    "editor.defaultFormatter": "manifoldgames.patina"
}
```

**Format Document** (Shift+Alt+F, or Shift+Option+F on macOS) formats a file once. A
file with a syntax error is left as it is until the error is fixed.

### The extension's settings

| Setting | Default | What it does |
|---|---|---|
| `patina.path` | `patina` | the `patina` binary: a name on your `PATH`, or a path, which may start with `~` or `${workspaceFolder}`. It serves Manifold mods, every host `patina.hosts` doesn't name, and files in no project |
| `patina.hosts` | none | the `patina` for each host's projects, by host: `toy`, `manifold`, or another host's name. Paths are read as `patina.path` reads them |
| `patina.server.extraArgs` | none | arguments added after `patina lsp` for the `patina.path` server, such as Manifold's `--engine <checkout>`; a `patina.hosts` server gets none |
| `patina.trace.server` | `off` | `messages` or `verbose` logs what VS Code and the server say to each other |

If the server doesn't start, the **Patina** output panel (**View → Output**, then
**Patina**) shows what it printed.

## Neovim

Neovim 0.11 and later configure a language server with `vim.lsp.config`. Add this to
your `init.lua`:

```lua
vim.filetype.add({ extension = { pta = 'patina' } })

vim.lsp.config('patina', {
  cmd = { 'patina', 'lsp' },
  filetypes = { 'patina' },
  root_markers = { 'patina.toml', 'mod.toml' },
})
vim.lsp.enable('patina')

-- `gc` comments a line out with `//`.
vim.api.nvim_create_autocmd('FileType', {
  pattern = 'patina',
  callback = function() vim.bo.commentstring = '// %s' end,
})

-- Format a Patina file each time it is saved.
vim.api.nvim_create_autocmd('BufWritePre', {
  pattern = '*.pta',
  callback = function() vim.lsp.buf.format() end,
})
```

If `patina` isn't on your `PATH`, write its full path in `cmd`. Neovim has no Patina
syntax file yet, so the colouring is what the server sends: labels and enum values.

## Helix

Add Patina to your `languages.toml` (in `~/.config/helix/`, or
`%AppData%\helix\` on Windows):

```toml
[language-server.patina]
command = "patina"
args = ["lsp"]

[[language]]
name = "patina"
scope = "source.patina"
file-types = ["pta"]
roots = ["patina.toml", "mod.toml"]
comment-tokens = ["//"]
indent = { tab-width = 4, unit = "    " }
language-servers = ["patina"]
auto-format = true
```

`auto-format` formats on save. Helix has no Patina grammar yet, so a file isn't
coloured, but errors, completion, hover and the rest work. `hx --health patina` says
whether Helix found the server.

## Emacs

Emacs 29 and later come with Eglot, a language server client. This makes a small mode
for `.pta` files and tells Eglot which server it uses:

```elisp
(define-derived-mode patina-mode prog-mode "Patina"
  (setq-local comment-start "// ")
  (setq-local indent-tabs-mode nil))
(add-to-list 'auto-mode-alist '("\\.pta\\'" . patina-mode))
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs '(patina-mode "patina" "lsp")))
```

Open a `.pta` file and run `M-x eglot`. `M-x eglot-format-buffer` formats it.

## Other editors

Any editor with a language server client can use Patina. Give it these:

| Setting | Value |
|---|---|
| Files | `*.pta` |
| Server command | `patina lsp`, talking on standard input and output (`--stdio` is accepted and changes nothing) |
| Project root | the folder with `patina.toml`, or `mod.toml` for a Manifold mod |
| Language id | `patina`; the server doesn't read it |

Manifold's `patina lsp` also takes `--engine <checkout>` and `--with <mod folder>`, or
the same as initialization options (`engine`, `with`); its documentation says when you
need them.

Some editors start a language server only from an extension written for the
language, and Patina has none for them yet:

- **Zed** needs a Zed extension to know `.pta` files and start the server.
- **JetBrains IDEs** (IntelliJ IDEA, RustRover, CLion and the rest) need a plugin.

## In the reference

- [Tooling](tooling.md): the `patina` command, the formatter, and how to read an error
- [Lexical structure](../reference/lexical.md): the words, numbers and text the
  colouring follows
- [Error codes](../reference/errors/README.md): every diagnostic the editor shows,
  with its fix
