// The Patina extension: the `.pta` language, and the language servers (`patina lsp`)
// started for it. Plain JavaScript, so the extension needs no build step.
//
// Each file is served by its project's host's `patina`: the nearest folder above the
// file with a `mod.toml` (Manifold) or a `patina.toml` (its `host`, else the toy)
// names the host, `patina.hosts` names that host's binary, and a host with no entry
// uses `patina.path`. One language client runs per distinct command line, started
// when the first file it serves opens, with a document selector limited to its
// projects' folders, so a file goes to exactly one server. When every project goes to
// `patina.path`'s server, that one client takes every Patina file, as it did before
// there were hosts; otherwise a saved file in no project goes to none (see `plan`).
//
// The commands and tasks that check, run, build, watch and format a project, and
// update `patina`, are in commands.js; what they run is in actions.js.

'use strict';

const cp = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');
const readline = require('readline');
const vscode = require('vscode');
const { LanguageClient, State, ErrorAction, CloseAction } = require('vscode-languageclient/node');
const { MANIFOLD, TOY, projectAt, projectOf, isManifoldVersion, pathKey } = require('./projects');
const { contextKeys } = require('./actions');
const commands = require('./commands');

const SETUP_URL = 'https://patinalang.org/book/editor-setup.html';
const HOSTS_URL = `${SETUP_URL}#a-workspace-with-more-than-one-host`;
const OPEN_SETUP = 'Open editor setup';
const OPEN_SETTINGS = 'Open settings';
const OPEN_SETTING = 'Open setting';
const SHOW_OUTPUT = 'Show output';

/** A start that fails sooner than this, saying it has no `lsp`, is an old patina. */
const QUICK_EXIT_MS = 10 * 1000;
/** How many of the server's last stderr lines a start failure keeps. */
const STDERR_KEPT = 20;
/** How long `patina --version` may take before its answer is taken as it stands. */
const VERSION_MS = 5 * 1000;
/** What a client's file watcher reports. */
const WATCHED = '**/{*.pta,patina.toml,mod.toml}';

/** The one output panel, a log channel, kept across restarts. */
let output;
/** The trace channel the clients write to (see `traceChannel`). */
let trace;
/** The status bar item naming the server of the active file. */
let status;
/** The restarts in order: one finishes before the next begins. */
let queue = Promise.resolve();
/** Whether a `reconcile` is queued and not yet begun: another would do nothing more. */
let pending = false;

/** Each running server by its key: its command line (see `plan`). */
const servers = new Map();
/** Each project known, found in the workspace or above an open file, by its folder's `pathKey`. */
const projects = new Map();
/** The keys of servers that failed to start: not started again until the command line changes or a restart. */
const failed = new Set();
/** What `patina --version` printed, by command. */
const versions = new Map();
/** The hosts the user has been told need their own `patina`, this session. */
const warned = new Set();
/** Where each open Patina file went in the last `reconcile`, by URI. */
let routes = new Map();
/** The binaries being replaced (see `pauseServers`), by `pathKey`: no server runs them until they are back. */
const paused = new Set();
/** The context keys last set, by name (see `updateContext`). */
const contextSet = new Map();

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


/**
 * Say that a server can't start, with the ways to fix it: `setting` is the setting
 * that names its binary. Doesn't wait for an answer.
 */
function explain(message, setting = 'patina.path') {
  vscode.window.showErrorMessage(message, OPEN_SETUP, OPEN_SETTINGS, SHOW_OUTPUT).then(
    async (choice) => {
      if (choice === OPEN_SETUP) {
        await vscode.env.openExternal(vscode.Uri.parse(SETUP_URL));
      } else if (choice === OPEN_SETTINGS) {
        await vscode.commands.executeCommand('workbench.action.openSettings', settingQuery(setting));
      } else if (choice === SHOW_OUTPUT) {
        output.show(true);
      }
    },
    () => {}
  );
}

/** What to search the Settings editor for to show `setting`: an entry of `patina.hosts` shows as the whole object. */
function settingQuery(setting) {
  return setting.startsWith('patina.hosts.') ? 'patina.hosts' : setting;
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
function errorHandler(command, setting) {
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
          `Patina: the language server (\`${command} lsp\`) stopped ${stops.length} times in three minutes, so it is not started again. The Patina output panel shows what it said; run "Patina: Restart language server" to try again.`,
          setting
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


/** What `command --version` prints (stdout and stderr), asked once per command until a restart. */
function versionOf(command) {
  let answer = versions.get(command);
  if (!answer) {
    answer = new Promise((resolve) => {
      const run = executable(command, ['--version']);
      let text = '';
      let child;
      try {
        child = cp.spawn(run.command, run.args, { ...run.options, windowsHide: true });
      } catch {
        resolve('');
        return;
      }
      const timer = setTimeout(() => {
        child.kill();
        resolve(text);
      }, VERSION_MS);
      const done = () => {
        clearTimeout(timer);
        resolve(text);
      };
      child.stdout.on('data', (d) => (text += d));
      child.stderr.on('data', (d) => (text += d));
      child.on('error', done);
      child.on('close', done);
    });
    versions.set(command, answer);
  }
  return answer;
}

/**
 * The binary that serves `host`'s projects (undefined: files in no project), as the
 * settings name it: `patina.hosts`'s entry for the host, else `patina.path` with
 * `patina.server.extraArgs`. `own` says it came from `patina.hosts`.
 */
function binaryFor(config, host) {
  const hosts = config.get('hosts') || {};
  const entry = host !== undefined && Object.prototype.hasOwnProperty.call(hosts, host) ? hosts[host] : undefined;
  if (typeof entry === 'string' && entry.trim()) {
    return { configured: entry, setting: `patina.hosts.${host}`, args: ['lsp'], own: true };
  }
  return {
    configured: config.get('path') || 'patina',
    setting: 'patina.path',
    args: ['lsp', ...(config.get('server.extraArgs') || [])],
    own: false,
  };
}

/** A document filter for the Patina files under `dir`. */
function under(dir) {
  return { scheme: 'file', language: 'patina', pattern: { baseUri: vscode.Uri.file(dir).toString(), pattern: '**/*' } };
}

/** The documents a server takes (see `plan`). */
function selectorOf(spec) {
  const untitled = { scheme: 'untitled', language: 'patina' };
  if (spec.catchAll) {
    return [{ scheme: 'file', language: 'patina' }, untitled];
  }
  const selector = [...spec.roots.values()].sort().map(under);
  if (spec.isDefault) {
    selector.push(untitled);
  }
  return selector;
}

/** `project`, remembered as a known project. */
function remember(project) {
  projects.set(pathKey(project.root), project);
  return project;
}

/** The open Patina documents a server could take: saved files and untitled ones. */
function patinaDocuments() {
  return vscode.workspace.textDocuments.filter(
    (d) => d.languageId === 'patina' && (d.uri.scheme === 'file' || d.uri.scheme === 'untitled')
  );
}

/**
 * The servers the settings and projects call for, by key, and where each open Patina
 * file goes. A server's key is its command line. Each takes the projects whose host
 * it serves (`roots`); the one `patina.path` names (`isDefault`) takes untitled files
 * too, and every file (`catchAll`) when every project goes to it. A server is
 * `needed` when an open file goes to it. A host other than Manifold with no
 * `patina.hosts` entry, whose fallback `patina.path` is Manifold's, is `refused`: its
 * files go nowhere.
 *
 * A saved file in no project goes to `patina.path`'s server only when that server
 * takes every file. Otherwise it goes to none (`loose`): the servers' selectors name
 * folders, and naming each such file would restart a server for it. Such files are
 * mostly a server's own (a host's prelude or a dependency's surface, which a
 * definition opens from a temporary folder), and the other host's server must not
 * be sent those.
 *
 * A project inside another project's folder that a different server takes would be
 * matched by both selectors; the two servers would both see its files.
 */
async function plan() {
  const config = vscode.workspace.getConfiguration('patina');
  const specs = new Map();
  const byHost = new Map();
  async function serverFor(host) {
    const id = host === undefined ? '' : `:${host}`;
    if (byHost.has(id)) {
      return byHost.get(id);
    }
    const binary = binaryFor(config, host);
    const command = findBinary(binary.configured);
    let got;
    if (
      host !== undefined &&
      host !== MANIFOLD &&
      !binary.own &&
      command &&
      isManifoldVersion(await versionOf(command))
    ) {
      got = { refused: command };
    } else {
      const key = command
        ? [pathKey(command), ...binary.args].join('\0')
        : ['missing', binary.configured, ...binary.args].join('\0');
      let spec = specs.get(key);
      if (!spec) {
        spec = {
          key,
          command,
          configured: binary.configured,
          setting: binary.setting,
          args: binary.args,
          hosts: new Set(),
          roots: new Map(),
          isDefault: false,
          needed: false,
        };
        specs.set(key, spec);
      }
      if (host === undefined) {
        spec.isDefault = true;
      } else {
        spec.hosts.add(host);
      }
      got = { spec };
    }
    byHost.set(id, got);
    return got;
  }

  const fallback = (await serverFor(undefined)).spec;
  const docs = patinaDocuments().map((doc) => ({
    doc,
    project: doc.uri.scheme === 'file' ? projectOf(doc.uri.fsPath) : undefined,
  }));
  for (const { project } of docs) {
    if (project) {
      remember(project);
    }
  }
  let allDefault = true;
  for (const project of projects.values()) {
    const got = await serverFor(project.host);
    if (got.spec) {
      got.spec.roots.set(pathKey(project.root), project.root);
    }
    if (got.spec !== fallback) {
      allDefault = false;
    }
  }
  const next = new Map();
  const refused = new Map();
  for (const { doc, project } of docs) {
    if (!project && doc.uri.scheme === 'file' && !allDefault) {
      next.set(doc.uri.toString(), { host: undefined, root: undefined, key: undefined, loose: true });
      continue;
    }
    const got = await serverFor(project?.host);
    if (got.spec) {
      got.spec.needed = true;
    } else if (!refused.has(project.host)) {
      refused.set(project.host, { command: got.refused, root: project.root });
    }
    next.set(doc.uri.toString(), {
      host: project?.host,
      root: project?.root,
      key: got.spec?.key,
      refused: got.refused,
    });
  }
  for (const spec of specs.values()) {
    spec.catchAll = spec === fallback && allDefault;
    spec.selector = selectorOf(spec);
    spec.signature = JSON.stringify(spec.selector);
  }
  return { specs, routes: next, refused };
}

/** What a server serves, for the output panel. */
function describe(spec) {
  if (spec.catchAll) {
    return 'every Patina file';
  }
  const parts = [];
  const hosts = [...spec.hosts].sort().join(', ');
  if (spec.roots.size) {
    parts.push(`${hosts || 'the'} projects in ${[...spec.roots.values()].sort().join(', ')}`);
  }
  if (spec.isDefault) {
    parts.push('untitled files');
  }
  return parts.join('; ');
}

/** Start the server `spec` describes. Says why when it can't. */
async function startServer(spec) {
  const { command, configured, setting, args } = spec;
  if (!command) {
    const where = configured.includes('/') || configured.includes('\\') ? '' : ' on the PATH';
    output.warn(`No \`${configured}\` found${where}.`);
    const fix =
      setting === 'patina.path'
        ? 'Install Patina or build it from patina-lang, then put it on your PATH or set "patina.path" to the binary.'
        : `Set "${setting}" to the binary.`;
    explain(
      `Patina: no \`${configured}\` command was found, so errors, completion and formatting are off. ${fix}`,
      setting
    );
    failed.add(spec.key);
    return;
  }
  const run = executable(command, args);
  const handler = errorHandler(command, setting);
  const heard = listener();
  const files = spec.catchAll
    ? [vscode.workspace.createFileSystemWatcher(WATCHED)]
    : [...spec.roots.values()].map((root) =>
        vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(vscode.Uri.file(root), WATCHED))
      );
  const server = { ...spec, client: undefined, watchers: files, sent: new Set() };
  const hosts = [...spec.hosts].sort().join(', ');
  const next = new PatinaClient(
    'patina',
    spec.isDefault || !hosts ? 'Patina' : `Patina (${hosts})`,
    { run, debug: run },
    {
      documentSelector: spec.selector,
      synchronize: { fileEvents: files },
      outputChannel: output,
      traceOutputChannel: trace,
      errorHandler: handler,
      stdioOptions: heard.stdioOptions,
      middleware: {
        didOpen(document, send) {
          server.sent.add(document.uri.toString());
          return send(document);
        },
      },
    }
  );
  output.info(`Starting ${command} ${args.join(' ')} for ${describe(spec)}`);
  const began = Date.now();
  next.starting = true;
  try {
    await next.start();
    handler.markStarted();
    server.client = next;
    servers.set(spec.key, server);
    next.onDidChangeState(() => updateStatus());
  } catch (e) {
    const reason = e && e.message ? e.message : String(e);
    await heard.drained(1000);
    for (const w of files) {
      w.dispose();
    }
    try {
      await next.dispose();
    } catch {
      // It never ran.
    }
    failed.add(spec.key);
    output.error(`The server did not start: ${reason}`);
    if (Date.now() - began < QUICK_EXIT_MS && hasNoLsp(heard.stderr)) {
      explain(
        `Patina: \`${command}\` has no \`lsp\` command, so it was built before editor support. Update it, or point "${setting}" at a patina that has \`lsp\`.`,
        setting
      );
    } else {
      const said = heard.stderr.filter((l) => l.trim()).slice(-3).join(' / ');
      explain(
        `Patina: \`${command} ${args.join(' ')}\` did not start: ${said || reason}. The Patina output panel shows the details.`,
        setting
      );
    }
  } finally {
    next.starting = false;
  }
}

/** Stop `server`'s client and its file watchers. */
async function stopServer(server) {
  servers.delete(server.key);
  const running = server.client;
  if (running && running.state !== State.Stopped) {
    try {
      await running.stop();
    } catch {
      // Already gone.
    }
  }
  for (const w of server.watchers) {
    w.dispose();
  }
}

/** Tell the user, once a session, that `host`'s files go to no server, and how to fix it. */
function warnRefused(host, command) {
  if (warned.has(host)) {
    return;
  }
  warned.add(host);
  const message =
    host === TOY
      ? `Patina: toy projects need the toy \`patina\`, and "patina.path" is Manifold's (\`${command}\`), so toy files aren't checked. Build the toy's \`patina\` from patina-lang and set "patina.hosts.toy" to it.`
      : `Patina: projects for the host \`${host}\` need that host's \`patina\`, and "patina.path" is Manifold's (\`${command}\`), so their files aren't checked. Set "patina.hosts.${host}" to that host's \`patina\`.`;
  output.warn(message);
  vscode.window.showWarningMessage(message, OPEN_SETTING, OPEN_SETUP).then(
    async (choice) => {
      if (choice === OPEN_SETTING) {
        await vscode.commands.executeCommand('workbench.action.openSettings', 'patina.hosts');
      } else if (choice === OPEN_SETUP) {
        await vscode.env.openExternal(vscode.Uri.parse(HOSTS_URL));
      }
    },
    () => {}
  );
}

/**
 * Bring the running servers in line with the settings, the projects and the open
 * files: stop each server no longer called for, restart each whose documents changed,
 * start each an open file needs, and say once which hosts have no server.
 */
async function reconcile() {
  const { specs, routes: next, refused } = await plan();
  const restart = new Set();
  for (const server of [...servers.values()]) {
    const spec = specs.get(server.key);
    if (!spec || spec.signature !== server.signature) {
      if (spec) {
        restart.add(spec.key);
        output.info(`Restarting ${server.command} for the projects it serves now.`);
      } else {
        output.info(`Stopping ${server.command}: no project needs it now.`);
      }
      await stopServer(server);
    }
  }
  routes = next;
  for (const spec of specs.values()) {
    const held = spec.command && paused.has(pathKey(spec.command));
    if ((spec.needed || restart.has(spec.key)) && !servers.has(spec.key) && !failed.has(spec.key) && !held) {
      await startServer(spec);
    }
  }
  for (const [host, { command }] of refused) {
    warnRefused(host, command);
  }
  updateStatus();
}

/** Queue a `reconcile`, unless one is queued and not yet begun. */
function schedule() {
  if (!pending) {
    pending = true;
    queue = queue
      .then(() => {
        pending = false;
        return reconcile();
      })
      .catch((e) => {
        pending = false;
        output.error(`Starting the servers failed: ${e && e.message ? e.message : e}`);
      });
  }
  return queue;
}

/** Stop every server and start what the open files need again, reading the settings and binaries afresh. */
function restartAll() {
  queue = queue
    .then(async () => {
      for (const server of [...servers.values()]) {
        await stopServer(server);
      }
      failed.clear();
      versions.clear();
      await reconcile();
    })
    .catch((e) => {
      output.error(`Restarting the servers failed: ${e && e.message ? e.message : e}`);
    });
  return queue;
}

/**
 * Stop each server running `command`, and start none until `resumeServers(command)`:
 * for a command about to be replaced, which Windows can't do while it runs. Resolves
 * to how many it stopped.
 */
function pauseServers(command) {
  const key = pathKey(command);
  paused.add(key);
  let stopped = 0;
  queue = queue
    .then(async () => {
      for (const server of [...servers.values()]) {
        if (server.command && pathKey(server.command) === key) {
          output.info(`Stopping ${server.command} while it is replaced.`);
          await stopServer(server);
          stopped++;
        }
      }
      updateStatus();
    })
    .catch((e) => {
      output.error(`Stopping the servers failed: ${e && e.message ? e.message : e}`);
    });
  return queue.then(() => stopped);
}

/** Start what the open files need of `command` again, reading it afresh (see `pauseServers`). */
function resumeServers(command) {
  const key = pathKey(command);
  paused.delete(key);
  for (const k of [...failed]) {
    if (k.split('\0')[0] === key) {
      failed.delete(k);
    }
  }
  versions.delete(command);
  return schedule();
}

/** The `patina` for `host`'s projects, as the settings name it, and where it is (`command`), if found. */
function binaryOf(host) {
  const binary = binaryFor(vscode.workspace.getConfiguration('patina'), host);
  return { ...binary, command: findBinary(binary.configured) };
}

/** Set the context keys the menus read: the active file's host and the projects' actions. */
function updateContext() {
  const doc = vscode.window.activeTextEditor?.document;
  const active =
    doc && doc.languageId === 'patina' && doc.uri.scheme === 'file' ? projectOf(doc.uri.fsPath) : undefined;
  const keys = contextKeys(projects.values(), active?.host);
  for (const [name, value] of Object.entries(keys)) {
    const was = contextSet.get(name);
    if (JSON.stringify(was) !== JSON.stringify(value)) {
      contextSet.set(name, value);
      vscode.commands.executeCommand('setContext', name, value);
    }
  }
}

/** The running server `uri`'s file went to in the last `reconcile`, if any. */
function serverOf(uri) {
  const route = routes.get(uri.toString());
  return route && route.key !== undefined ? servers.get(route.key) : undefined;
}

/** Show which `patina` serves the active file, in the status bar. */
function updateStatus() {
  if (!status) {
    return;
  }
  updateContext();
  const doc = vscode.window.activeTextEditor?.document;
  if (!doc || doc.languageId !== 'patina') {
    status.hide();
    return;
  }
  const route = routes.get(doc.uri.toString());
  const label = route ? route.host || 'no project' : '…';
  const where = route && route.root ? `The ${route.host} project in ${route.root}` : 'A file in no project';
  const server = serverOf(doc.uri);
  status.command = 'patina.showActions';
  if (route && route.loose) {
    status.text = `$(circle-slash) Patina: ${label}`;
    status.tooltip = `${where}: not checked. In a workspace whose projects use more than one \`patina\`, a file outside every project goes to none; move it into a project's folder.`;
  } else if (route && route.refused) {
    status.text = `$(warning) Patina: ${label}`;
    status.tooltip = `${where}. No server: "patina.path" is Manifold's \`patina\`; set "patina.hosts.${route.host}" to the ${route.host}'s \`patina\`.`;
  } else if (server && server.client && server.client.isRunning()) {
    status.text = `Patina: ${label}`;
    status.tooltip = `${where}, served by ${server.command} ${server.args.join(' ')}`;
  } else if (route && route.key !== undefined && paused.has(route.key.split('\0')[0])) {
    status.text = `$(sync~spin) Patina: ${label}`;
    status.tooltip = `${where}. Its \`patina\` is being replaced; its server starts again when that is done.`;
  } else if (route && route.key !== undefined && failed.has(route.key)) {
    status.text = `$(error) Patina: ${label}`;
    status.tooltip = `${where}. Its server did not start: the Patina output panel says why.`;
  } else {
    status.text = `$(sync~spin) Patina: ${label}`;
    status.tooltip = `${where}. Its server is starting.`;
  }
  status.tooltip += '\n\nClick for the Patina commands.';
  status.show();
}

/** Every project in the workspace's folders, found once at the start. */
async function scan() {
  const manifests = await vscode.workspace.findFiles(
    '**/{mod.toml,patina.toml}',
    '**/{node_modules,target,.git}/**',
    5000
  );
  for (const uri of manifests) {
    const project = projectAt(path.dirname(uri.fsPath));
    if (project) {
      remember(project);
    }
  }
}

/** A manifest made, changed or removed: the project in its folder, as it is now. */
function manifestChanged(uri) {
  const dir = path.dirname(uri.fsPath);
  const project = projectAt(dir);
  if (project) {
    remember(project);
  } else {
    projects.delete(pathKey(dir));
  }
  schedule();
}

async function activate(context) {
  output = vscode.window.createOutputChannel('Patina', { log: true });
  trace = traceChannel(output);
  status = vscode.window.createStatusBarItem('patina.server', vscode.StatusBarAlignment.Right, 100);
  status.name = 'Patina language server';
  const manifests = vscode.workspace.createFileSystemWatcher('**/{mod.toml,patina.toml}');
  context.subscriptions.push(
    output,
    trace,
    status,
    manifests,
    manifests.onDidCreate(manifestChanged),
    manifests.onDidChange(manifestChanged),
    manifests.onDidDelete(manifestChanged),
    vscode.commands.registerCommand('patina.restartServer', restartAll),
    vscode.commands.registerCommand('patina.showOutput', () => output.show(true)),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (
        e.affectsConfiguration('patina.path') ||
        e.affectsConfiguration('patina.server') ||
        e.affectsConfiguration('patina.hosts')
      ) {
        schedule();
      }
    }),
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (doc.languageId === 'patina') {
        schedule();
      }
    }),
    vscode.window.onDidChangeActiveTextEditor(() => updateStatus())
  );
  const actions = commands.register(context, {
    output,
    settled: () => queue,
    projects: () => [...projects.values()],
    binary: binaryOf,
    versionOf,
    pause: pauseServers,
    resume: resumeServers,
    explain,
    executable,
    routeOf: (uri) => routes.get(uri.toString()),
  });
  queue = queue
    .then(scan)
    .catch((e) => {
      output.warn(`Looking for projects failed: ${e && e.message ? e.message : e}`);
    });
  await schedule();
  // What the integration tests look at.
  return {
    /** The client serving the active file, else undefined. */
    get client() {
      const doc = vscode.window.activeTextEditor?.document;
      return doc ? serverOf(doc.uri)?.client : undefined;
    },
    /** Each running server: its command line, hosts, folders, client, and the files sent to it. */
    get servers() {
      return [...servers.values()].map((s) => ({
        command: s.command,
        args: s.args,
        hosts: [...s.hosts],
        roots: [...s.roots.values()],
        catchAll: s.catchAll,
        client: s.client,
        sent: [...s.sent],
      }));
    },
    /**
     * Where `uri`'s file went: its host and project folder, its server's command, or
     * that it went to none, its host refused or the file in no project.
     */
    route(uri) {
      const route = routes.get(uri.toString());
      if (!route) {
        return undefined;
      }
      return {
        host: route.host,
        root: route.root,
        refused: !!route.refused,
        loose: !!route.loose,
        command: serverOf(uri)?.command,
      };
    },
    /** The status bar item's text, and whether it shows. */
    get status() {
      return { text: status.text, tooltip: status.tooltip, command: status.command };
    },
    /** Resolves when the restarts asked for so far have finished. */
    settled() {
      return queue;
    },
    /** Each run of a Patina task: its action, project folder, output and exit code (once done). */
    get runs() {
      return [...actions.runs];
    },
    /** The context keys the menus read, as last set. */
    get context() {
      return Object.fromEntries(contextSet);
    },
    /** The task the command for `action` would run, on `project` (`{ root, host }`). */
    taskFor: actions.taskFor,
  };
}

async function deactivate() {
  for (const server of [...servers.values()]) {
    await stopServer(server);
  }
}

module.exports = { activate, deactivate, findBinary, hasNoLsp };
