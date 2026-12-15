// The Patina extension: the `.pta` language, and the language server `patina lsp`
// started for it. Plain JavaScript, so the extension needs no build step.

'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');
const readline = require('readline');
const vscode = require('vscode');
const { LanguageClient, State, ErrorAction, CloseAction } = require('vscode-languageclient/node');

const SETUP_URL = 'https://patinalang.org/book/editor-setup.html';
const OPEN_SETUP = 'Open editor setup';
const OPEN_SETTINGS = 'Open settings';
const SHOW_OUTPUT = 'Show output';

/** A start that fails sooner than this, saying it has no `lsp`, is an old patina. */
const QUICK_EXIT_MS = 10 * 1000;
/** How many of the server's last stderr lines a start failure keeps. */
const STDERR_KEPT = 20;

/** The client while a server runs, else undefined. */
let client;
/** The file watcher the running client was given. */
let watcher;
/** The one output panel, a log channel, kept across restarts. */
let output;
/** The trace channel the client writes to (see `traceChannel`). */
let trace;
/** The restarts in order: one finishes before the next begins. */
let queue = Promise.resolve();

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

/** `s` as one argument of a `cmd.exe` command line. */
function cmdQuote(s) {
  return /^[\w\-.:\\/=@+,]+$/.test(s) ? s : `"${s.replace(/"/g, '""')}"`;
}

/**
 * How to run `command` with `args`. Node runs a Windows `.cmd` or `.bat` only through
 * a shell, which reads the command line itself: it is given whole, quoted here.
 */
function executable(command, args) {
  const options = { env: process.env };
  if (process.platform === 'win32' && /\.(cmd|bat)$/i.test(command)) {
    return {
      command: [command, ...args].map(cmdQuote).join(' '),
      args: [],
      options: { ...options, shell: true },
    };
  }
  return { command, args, options };
}

/** Say that the server can't start, with the ways to fix it. Doesn't wait for an answer. */
function explain(message) {
  vscode.window.showErrorMessage(message, OPEN_SETUP, OPEN_SETTINGS, SHOW_OUTPUT).then(
    async (choice) => {
      if (choice === OPEN_SETUP) {
        await vscode.env.openExternal(vscode.Uri.parse(SETUP_URL));
      } else if (choice === OPEN_SETTINGS) {
        await vscode.commands.executeCommand('workbench.action.openSettings', 'patina.path');
      } else if (choice === SHOW_OUTPUT) {
        output.show(true);
      }
    },
    () => {}
  );
}

/**
 * The client's trace channel: the Patina log channel, with `patina.trace.server`
 * honoured. Language client 12 traces only while its trace channel's log level is
 * Trace, and then reads `patina.trace.server` for how much; this channel reports
 * Trace while the setting is on, and writes the trace where the channel's own level
 * shows it.
 */
function traceChannel(channel) {
  const changed = new vscode.EventEmitter();
  const on = () => vscode.workspace.getConfiguration('patina').get('trace.server', 'off') !== 'off';
  const level = () => (on() ? vscode.LogLevel.Trace : channel.logLevel);
  const listeners = [
    channel.onDidChangeLogLevel(() => changed.fire(level())),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('patina.trace.server')) {
        changed.fire(level());
      }
    }),
  ];
  return {
    get name() {
      return channel.name;
    },
    get logLevel() {
      return level();
    },
    onDidChangeLogLevel: changed.event,
    trace(message, ...args) {
      if (channel.logLevel === vscode.LogLevel.Trace) {
        channel.trace(message, ...args);
      } else {
        channel.info(message, ...args);
      }
    },
    debug: (message, ...args) => channel.debug(message, ...args),
    info: (message, ...args) => channel.info(message, ...args),
    warn: (message, ...args) => channel.warn(message, ...args),
    error: (error, ...args) => channel.error(error, ...args),
    append: (value) => channel.append(value),
    appendLine: (value) => channel.appendLine(value),
    replace: (value) => channel.replace(value),
    clear: () => channel.clear(),
    show: (...args) => channel.show(...args),
    hide: () => channel.hide(),
    dispose() {
      for (const l of listeners) {
        l.dispose();
      }
      changed.dispose();
    },
  };
}

/**
 * The language client, except that while `start` runs, a failure the client would
 * force onto the screen goes to the output panel only: `start` says it once, with
 * what went wrong.
 */
class PatinaClient extends LanguageClient {
  error(message, data, showNotification = true) {
    const quiet = this.starting && showNotification === 'force';
    return super.error(message, data, quiet ? false : showNotification);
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

/** Each line `input` gives, to `each`. */
function eachLine(input, each) {
  readline
    .createInterface({ input, crlfDelay: Infinity, terminal: false, historySize: 0 })
    .on('line', each);
}

/**
 * What a server prints: to the output panel, as the client does by default, and its
 * last stderr lines kept, for a start that fails to say why.
 */
function listener() {
  const stderr = [];
  let closed;
  const done = new Promise((resolve) => {
    closed = resolve;
  });
  return {
    stderr,
    /** Resolves when stderr ends, or after `ms`, whichever is first. */
    drained(ms) {
      return Promise.race([done, new Promise((resolve) => setTimeout(resolve, ms))]);
    },
    stdioOptions: {
      stdout: (input, channel) => eachLine(input, (line) => channel.info(line)),
      stderr: (input, channel) => {
        input.once('close', closed);
        eachLine(input, (line) => {
          channel.error(line);
          stderr.push(line);
          if (stderr.length > STDERR_KEPT) {
            stderr.shift();
          }
        });
      },
    },
  };
}

/**
 * Whether what a server printed before it stopped says it is a patina with no `lsp`
 * command: it named `lsp` as a command it doesn't know, or printed a usage that
 * doesn't list `lsp`.
 */
function hasNoLsp(stderr) {
  const text = stderr.join('\n');
  if (/\b(no|unknown|unrecognized|invalid)\s+(sub)?command\b\W{0,3}lsp\b/i.test(text)) {
    return true;
  }
  return /^\s*usage:\s*patina\b/im.test(text) && !/\blsp\b/.test(text);
}

/** Start the server the settings name. */
async function start() {
  const config = vscode.workspace.getConfiguration('patina');
  const configured = config.get('path') || 'patina';
  const command = findBinary(configured);
  if (!command) {
    const where = configured.includes('/') || configured.includes('\\') ? '' : ' on the PATH';
    output.warn(`No \`${configured}\` found${where}.`);
    explain(
      `Patina: no \`${configured}\` command was found, so errors, completion and formatting are off. Install Patina or build it from patina-lang, then put it on your PATH or set "patina.path" to the binary.`
    );
    return;
  }
  const extra = config.get('server.extraArgs') || [];
  const args = ['lsp', ...extra];
  const run = executable(command, args);
  const handler = errorHandler(command);
  const heard = listener();
  const files = vscode.workspace.createFileSystemWatcher('**/{*.pta,patina.toml,mod.toml}');
  const next = new PatinaClient(
    'patina',
    'Patina',
    { run, debug: run },
    {
      documentSelector: [
        { scheme: 'file', language: 'patina' },
        { scheme: 'untitled', language: 'patina' },
      ],
      synchronize: { fileEvents: files },
      outputChannel: output,
      traceOutputChannel: trace,
      errorHandler: handler,
      stdioOptions: heard.stdioOptions,
    }
  );
  output.info(`Starting ${command} ${args.join(' ')}`);
  const began = Date.now();
  next.starting = true;
  try {
    await next.start();
    handler.markStarted();
    client = next;
    watcher = files;
  } catch (e) {
    const reason = e && e.message ? e.message : String(e);
    await heard.drained(1000);
    files.dispose();
    try {
      await next.dispose();
    } catch {
      // It never ran.
    }
    output.error(`The server did not start: ${reason}`);
    if (Date.now() - began < QUICK_EXIT_MS && hasNoLsp(heard.stderr)) {
      explain(
        `Patina: \`${command}\` has no \`lsp\` command, so it was built before editor support. Update it, or point "patina.path" at a patina that has \`lsp\`.`
      );
    } else {
      const said = heard.stderr.filter((l) => l.trim()).slice(-3).join(' / ');
      explain(
        `Patina: \`${command} ${args.join(' ')}\` did not start: ${said || reason}. The Patina output panel shows the details.`
      );
    }
  } finally {
    next.starting = false;
  }
}

/** Stop the server, if one runs. */
async function stop() {
  const running = client;
  const files = watcher;
  client = undefined;
  watcher = undefined;
  if (running && running.state !== State.Stopped) {
    try {
      await running.stop();
    } catch {
      // Already gone.
    }
  }
  if (files) {
    files.dispose();
  }
}

/** Stop the server and start it again, after any restart already under way. */
function restart() {
  queue = queue.then(stop).then(start).catch((e) => {
    output.error(`Restarting the server failed: ${e && e.message ? e.message : e}`);
  });
  return queue;
}

async function activate(context) {
  output = vscode.window.createOutputChannel('Patina', { log: true });
  trace = traceChannel(output);
  context.subscriptions.push(
    output,
    trace,
    vscode.commands.registerCommand('patina.restartServer', restart),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('patina.path') || e.affectsConfiguration('patina.server')) {
        restart();
      }
    })
  );
  queue = queue.then(start).catch((e) => {
    output.error(`Starting the server failed: ${e && e.message ? e.message : e}`);
  });
  await queue;
  // What the integration tests look at.
  return {
    get client() {
      return client;
    },
    /** Resolves when the restarts asked for so far have finished. */
    settled() {
      return queue;
    },
  };
}

function deactivate() {
  return stop();
}

module.exports = { activate, deactivate, findBinary, hasNoLsp };
