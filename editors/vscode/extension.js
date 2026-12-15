// The Patina extension: the `.pta` language, and the language server `patina lsp`
// started for it. Plain JavaScript, so the extension needs no build step.

'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');
const vscode = require('vscode');
const {
  LanguageClient,
  State,
  ErrorAction,
  CloseAction,
} = require('vscode-languageclient/node');

const SETUP_URL = 'https://patinalang.org/book/editor-setup.html';
const OPEN_SETUP = 'Open editor setup';
const OPEN_SETTINGS = 'Open settings';
const SHOW_OUTPUT = 'Show output';

/** The client while a server runs, else undefined. */
let client;
/** The one output panel, kept across restarts. */
let output;

/** `p` with `~` and `${workspaceFolder}` filled in. */
function expand(p) {
  const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  let out = p.trim();
  if (out === '~' || out.startsWith('~/') || out.startsWith('~\\')) {
    out = path.join(os.homedir(), out.slice(1));
  }
  if (folder) {
    out = out.replace(/\$\{workspaceFolder\}/g, folder);
  }
  return out;
}

/** Whether `file` is a file this process may run. */
function runnable(file) {
  try {
    if (!fs.statSync(file).isFile()) {
      return false;
    }
    if (process.platform !== 'win32') {
      fs.accessSync(file, fs.constants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

/** `file` itself, or on Windows with one of `PATHEXT`'s extensions: the first that runs. */
function withExtensions(file) {
  const candidates = [file];
  if (process.platform === 'win32' && !path.extname(file)) {
    const exts = (process.env.PATHEXT || '.EXE;.CMD;.BAT;.COM').split(';');
    for (const ext of exts) {
      if (ext) {
        candidates.push(file + ext.toLowerCase());
      }
    }
  }
  return candidates.find(runnable);
}

/**
 * The binary `configured` names, as an absolute path: a bare name is looked up on
 * the `PATH`, a relative path is read from the first workspace folder. Undefined
 * when there is none.
 */
function findBinary(configured) {
  const given = expand(configured || 'patina');
  const bare = !given.includes('/') && !given.includes('\\');
  if (bare) {
    for (const dir of (process.env.PATH || '').split(path.delimiter)) {
      if (dir) {
        const found = withExtensions(path.join(dir, given));
        if (found) {
          return found;
        }
      }
    }
    return undefined;
  }
  const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  const full = path.isAbsolute(given) || !folder ? given : path.join(folder, given);
  return withExtensions(full);
}

/** Say that the server can't start, with the ways to fix it. */
async function explain(message) {
  const choice = await vscode.window.showErrorMessage(
    message,
    OPEN_SETUP,
    OPEN_SETTINGS,
    SHOW_OUTPUT
  );
  if (choice === OPEN_SETUP) {
    await vscode.env.openExternal(vscode.Uri.parse(SETUP_URL));
  } else if (choice === OPEN_SETTINGS) {
    await vscode.commands.executeCommand('workbench.action.openSettings', 'patina.path');
  } else if (choice === SHOW_OUTPUT) {
    output.show(true);
  }
}

/**
 * The client's error handler: restart a server that stops, unless it never started
 * or stops four times in three minutes, and then say so instead of failing silently.
 */
function errorHandler(command) {
  const stops = [];
  let started = false;
  return {
    markStarted() {
      started = true;
    },
    error() {
      return { action: ErrorAction.Continue };
    },
    closed() {
      if (!started) {
        // `start()` rejects too: `start` says it once.
        return { action: CloseAction.DoNotRestart, handled: true };
      }
      const now = Date.now();
      stops.push(now);
      while (stops.length && now - stops[0] > 3 * 60 * 1000) {
        stops.shift();
      }
      if (stops.length >= 4) {
        explain(
          `Patina: the language server (\`${command} lsp\`) stopped ${stops.length} times in three minutes, so it is not started again. The Patina output panel shows what it said; run "Patina: Restart language server" to try again.`
        );
        return { action: CloseAction.DoNotRestart, handled: true };
      }
      return { action: CloseAction.Restart, handled: true };
    },
  };
}

/** Start the server the settings name. */
async function start() {
  const config = vscode.workspace.getConfiguration('patina');
  const configured = config.get('path') || 'patina';
  const command = findBinary(configured);
  if (!command) {
    output.appendLine(`No \`${configured}\` found${configured.includes('/') || configured.includes('\\') ? '' : ' on the PATH'}.`);
    await explain(
      `Patina: no \`${configured}\` command was found, so errors, completion and formatting are off. Install Patina or build it from patina-lang, then put it on your PATH or set "patina.path" to the binary.`
    );
    return;
  }
  const extra = config.get('server.extraArgs') || [];
  const args = ['lsp', ...extra];
  const executable = { command, args, options: { env: process.env } };
  const handler = errorHandler(command);
  const next = new LanguageClient(
    'patina',
    'Patina',
    { run: executable, debug: executable },
    {
      documentSelector: [
        { scheme: 'file', language: 'patina' },
        { scheme: 'untitled', language: 'patina' },
      ],
      synchronize: {
        fileEvents: vscode.workspace.createFileSystemWatcher(
          '**/{*.pta,patina.toml,mod.toml}'
        ),
      },
      outputChannel: output,
      errorHandler: handler,
    }
  );
  output.appendLine(`Starting ${command} ${args.join(' ')}`);
  try {
    await next.start();
    handler.markStarted();
    client = next;
  } catch (e) {
    try {
      await next.dispose();
    } catch {
      // It never ran.
    }
    output.appendLine(`The server did not start: ${e && e.message ? e.message : e}`);
    await explain(
      `Patina: \`${command} lsp\` did not start. A patina built before editor support has no \`lsp\` command: update it, or point "patina.path" at one that has. The Patina output panel shows what it said.`
    );
  }
}

/** Stop the server, if one runs. */
async function stop() {
  const running = client;
  client = undefined;
  if (running && running.state !== State.Stopped) {
    try {
      await running.stop();
    } catch {
      // Already gone.
    }
  }
}

async function restart() {
  await stop();
  await start();
}

function activate(context) {
  output = vscode.window.createOutputChannel('Patina');
  context.subscriptions.push(
    output,
    vscode.commands.registerCommand('patina.restartServer', restart),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('patina.path') || e.affectsConfiguration('patina.server')) {
        restart();
      }
    })
  );
  return start();
}

function deactivate() {
  return stop();
}

module.exports = { activate, deactivate, findBinary };
