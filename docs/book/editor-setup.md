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

The language server is a command of the `patina` binary, and both builds of it have
one:

- **The core's `patina`**, which this book uses. It checks toy projects: folders with
  a `patina.toml`. You build it from the patina-lang repository, as
  [Getting started](getting-started.md#build-the-toolchain-from-source) shows. The
  binary is `target/debug/patina` (`patina.exe` on Windows) in your checkout.
- **Manifold's `patina`**, for Manifold mods: folders with a `mod.toml`. Manifold's
  installer puts it on your computer. See
  [Manifold's documentation](https://docs.manifold.quest/).

Check that yours has the server. Run it with no arguments, and `lsp` is among the
commands it lists:

```text
$ patina
usage: patina fmt [--check] [paths]
       patina --version
       patina check <dir>
       patina build <dir>
       patina run <dir> [<entry>] [--ticks <n>] [--fresh] [--fire "<tick> <event> <values>"]
       patina interface check <file> [--mod <id>]
       patina lsp
```

A `patina` built before editor support has no `lsp` command. Pull the repository and
build it again.

Your editor starts `patina` itself, so it has to find it. Either put the folder that
holds it on your `PATH`, or give your editor the binary's full path, as each section
below shows.

## Visual Studio Code

### Install the extension

The Patina extension isn't on the Visual Studio Marketplace yet. You install it from
its file, `patina-0.1.0.vsix`. Manifold's installer adds it for you when VS Code is on
your computer. To build the file yourself from a patina-lang checkout, you need
[Node.js](https://nodejs.org/):

```sh
editors/vscode/build.sh target/vscode
```

On Windows, in PowerShell, run `editors\vscode\build.ps1 target\vscode` instead. The
script prints the path of the `.vsix` it wrote.

Install it from a terminal:

```sh
code --install-extension patina-0.1.0.vsix
```

Or, in VS Code, open the Extensions view (Ctrl+Shift+X, or Cmd+Shift+X on macOS),
choose **…** at the top of the view, then **Install from VSIX…**, and pick the file.

Open a `.pta` file. It is coloured, and after a moment its mistakes are underlined.
Hover over an underline to read the error, and choose the light bulb to apply a fix.

### Point it at `patina`

The extension runs `patina lsp`, finding `patina` on your `PATH`. If it isn't there,
the extension says so, with a link to this page. Set `patina.path` to the binary
instead: open the settings (Ctrl+, or Cmd+, on macOS), search for `patina.path`, and
enter the full path, such as `C:\src\patina-lang\target\debug\patina.exe`. The
extension restarts the server when you change it.

After you rebuild `patina`, run **Patina: Restart language server** from the Command
Palette (Ctrl+Shift+P, or Cmd+Shift+P on macOS) to start the new one.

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
| `patina.path` | `patina` | the `patina` binary: a name on your `PATH`, or a path, which may start with `~` or `${workspaceFolder}` |
| `patina.server.extraArgs` | none | arguments added after `patina lsp`, such as Manifold's `--engine <checkout>` |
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
