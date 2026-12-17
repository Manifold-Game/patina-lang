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

Every editor runs one command, `patina`: the front-end that comes with Patina. It
works out which host a project is for and runs that host's own program, so the same
`patina lsp` serves a toy project from this book and a Manifold mod. You need `patina`
and the program of each host you use:

- **The toy's program, `patina-toy`**, which this book uses. It checks toy projects:
  folders whose `patina.toml` says `host = "toy"`. [Getting
  started](getting-started.md#build-the-toolchain-from-source) installs it and `patina`
  from the patina-lang repository.
- **Manifold's program, `patina-manifold`**, for Manifold mods: folders with a
  `mod.toml`. Manifold's installer puts it beside its own `patina`. See
  [Manifold's documentation](https://docs.manifold.quest/).

`patina which` shows which host and program serve a folder, and how `patina` found the
program:

```text
$ patina which hosts/toy/examples/counter
host      toy
program   /home/you/.cargo/bin/patina-toy (sibling)
project   /home/you/patina-lang/hosts/toy/examples/counter
manifest  /home/you/patina-lang/hosts/toy/examples/counter/patina.toml
```

A host's program built before editor support has no `lsp` command. Pull the repository
and build it again.

Your editor starts `patina` itself, so it has to find it. Either put the folder that
holds it on your `PATH`, or give your editor its full path, as each section below
shows.

## Visual Studio Code

### Install the extension

The Patina extension isn't on the Visual Studio Marketplace yet. You install it from
its file, `patina-0.5.0.vsix`. Manifold's installer adds it for you when VS Code is on
your computer. To build the file yourself from a patina-lang checkout, you need
[Node.js](https://nodejs.org/):

```sh
editors/vscode/build.sh target/vscode
```

On Windows, in PowerShell, run `editors\vscode\build.ps1 target\vscode` instead. The
script prints the path of the `.vsix` it wrote.

Install it from a terminal:

```sh
code --install-extension patina-0.5.0.vsix
```

Or, in VS Code, open the Extensions view (Ctrl+Shift+X, or Cmd+Shift+X on macOS),
choose **…** at the top of the view, then **Install from VSIX…**, and pick the file.

Open a `.pta` file. It is coloured, and after a moment its mistakes are underlined.
Hover over an underline to read the error, and choose the light bulb to apply a fix.

### Install the patina command

The extension runs `patina`, finding it on your `PATH`. Install it the way [Getting
started](getting-started.md#build-the-toolchain-from-source) shows (`cargo install
--path crates/patina-cli` and `cargo install --path crates/patina-toy` in a patina-lang
checkout), or with Manifold's installer, which installs `patina` with Manifold's host.
VS Code reads your `PATH` when it starts, so restart it after installing.

If the extension finds no `patina`, or finds one from before the front-end (such as
Manifold's preview.5 `patina`, which doesn't know `patina which`), it says so, with a
button to this section and one to the settings. To use a `patina` that isn't on your
`PATH`, open the settings (Ctrl+, or Cmd+, on macOS), search for `patina.path`, and
enter its full path, such as `C:\src\patina-lang\target\debug\patina.exe`. It is the
extension's one setting for which program to run.

### One patina for every host

A workspace can hold projects for different hosts, such as a Manifold mod beside a
toy project from this book. The extension asks `patina` which host each project is
for: for each folder with a `patina.toml` or a `mod.toml`, and each open file's folder,
it runs `patina which <folder> --json`, the same answer a terminal gets. It asks again
when a `patina.toml` or `mod.toml` is added, changed or removed.

It starts one language server for each host, `patina --host <host> lsp`, when you open
the first file of that host's projects, and each checks only its own host's projects:
the mod's files go to Manifold's, the toy project's to the toy's. **Patina: Restart
language server** asks `patina` again and restarts them all.

A saved `.pta` file in no project goes to the one server while every project in the
workspace is one host's. In a workspace whose projects have more than one host, it
goes to none: move it into a project's folder to check it.

#### A host you build yourself

`patina` finds a host's program beside itself, then on your `PATH`. To run a build of
your own instead, such as the toy from your patina-lang checkout, link it in a terminal:

```sh
patina hosts link toy C:\src\patina-lang\target\debug\patina-toy.exe
```

A link is kept until `patina hosts unlink toy`, and always runs whatever `cargo build`
last wrote to that file. The terminal and the editor both use it: the extension
notices the link while VS Code is open and restarts only the toy's server. `patina
hosts` lists every host `patina` can find, and how it found each.

#### The status bar

The status bar shows the host of the file you are editing: `Patina: toy` for a toy
project's file, `Patina: manifold` for a mod's, and `Patina: no project` for a file in
no project. Hover over it to see:

- **Host**: the host the project is for;
- **Program**: the host's program, and how `patina` found it: *linked with `patina
  hosts link`*, *beside patina*, or *on the PATH*;
- **Project**: the project's folder;
- **Server**: the command it runs, and whether it is running.

Click it for a menu of the Patina commands, with **Show output** for the **Patina**
output panel. A warning sign beside it means the file has no server, and the tooltip
says why; an error sign means its server didn't start.

#### When a host is missing

If a project's host isn't installed, the extension shows what `patina` says, such as
`this is a project for the "toy" host, and no patina-toy is installed`, once a session,
with two buttons:

- **Link a build…** picks a built program, such as your checkout's
  `target/debug/patina-toy.exe`, and runs `patina hosts link toy` on it. The toy's server
  starts, and the other hosts' servers keep running.
- **Open editor setup** opens this page.

Until then the toy's files are coloured, but have no errors, completion or formatting,
and none of them is sent to another host's server. A link to a file that is gone, or to
a program that doesn't answer as a host, gets the same message and buttons. A
`patina.toml` that names no host gets a button that opens it: add `host = "toy"` under
`[package]`.

### Commands and buttons

You can make, check, run, build and format a project without typing `patina` in a
terminal. Each command is in the Command Palette as **Patina: …**, and works on the
project of the file you are editing. With no project file open, it asks which project
when the workspace has more than one.

| Command | What it does |
|---|---|
| **New project…** | makes a project with `patina new`: asks which host when more than one can, then for the new project's folder; then opens it here, in a new window, or added to the workspace, and shows its first script |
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

Each command runs `patina` on the project's folder, as you would in a terminal, and
`patina` runs the project's host. It shows its output in a terminal.

**New project…** asks `patina` which hosts it has (`patina hosts --json`) and offers
those that can make projects; with only one, such as the toy, it doesn't ask. In the
folder dialog, go to where the project should be and type the new folder's name: the
toy names the project after the folder, so give it a lowercase name such as `garden`.
It then runs `patina new <folder> --host <host>`, and shows what went wrong if the host
refuses, such as a folder that already holds files. A window with no folder open
offers it in the Explorer, as **New Patina Project**, and the status bar's menu has it
too.

A `.pta` file's editor title has two buttons: a check mark for **Check project**, and
a play button for **Run project** in a toy project, or a package for **Build mod** in a
mod. The other commands are in the editor's **…** menu, and in the Explorer when you
right-click a project's folder or a `.pta` file. Clicking `Patina: toy` or
`Patina: manifold` in the status bar opens a menu of them all.

Check, build and run put each error in the **Problems** panel. Their entries say
`patina task`, and the language server's say `patina`, so a file you have open can
list the same error twice, once from each. The next check, build or run replaces the
entries of the last. Each host prints errors in its own form, and the task reads the
one its project's host prints.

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

**Patina: Update the toy patina** asks `patina` which program runs the toy, and finds
your patina-lang checkout from it: the nearest folder above the program with a
`Cargo.toml` and a `.git`. In it, it runs `git pull --ff-only`, then
`cargo build -p patina-toy --bin patina-toy`; `patina` itself needs no rebuild. The toy's
language server stops while cargo builds and starts again when it is done. If you have
local changes that stop the pull, it says so and builds nothing: commit or stash them
and run it again. It never forces a pull.

If the toy's program isn't in a checkout, such as one installed with `cargo install`,
it says so, with **Link a build…** to link the `patina-toy` you build in your checkout
instead. And if `patina` runs a toy that isn't the build it just made, and isn't a link,
it offers to link the build, so that the terminal and the editor run it from then on.

**Patina: Update Manifold's patina** runs Manifold's installer again in a terminal.
On Windows that is:

```text
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://docs.manifold.quest/patina/install.ps1 | iex"
```

and on Linux and macOS:

```sh
curl -fsSL https://docs.manifold.quest/patina/install.sh | sh
```

When it is done, Manifold's language server starts again with the new
`patina-manifold`. The first time you install it, the installer adds its folder to your
`PATH`, which VS Code reads only when it starts, so the extension asks you to restart
VS Code.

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
| `patina.path` | `patina` | the `patina` front-end: a name on your `PATH`, or a path, which may start with `~` or `${workspaceFolder}` |
| `patina.server.extraArgs` | none | arguments added after `lsp` for a host's server, by host, such as `{ "manifold": ["--engine", "<checkout>"] }` for Manifold's `--engine` |
| `patina.trace.server` | `off` | `messages` or `verbose` logs what VS Code and the server say to each other |

Which program runs each host is `patina`'s to decide, through its links (`patina hosts
link`), not a setting. If a server doesn't start, the **Patina** output panel (**View →
Output**, then **Patina**) shows what it printed, and each answer `patina which` gave.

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
