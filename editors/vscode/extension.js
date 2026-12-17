// The Patina extension: the `.pta` language, and the language servers started for it.
// Plain JavaScript, so the extension needs no build step.
//
// The extension runs one program, the `patina` front-end that `patina.path` names, and
// asks it everything about hosts. For each folder that holds a project manifest, and
// each open file's folder, it runs `patina which <folder> --json` (front.js), which
// names the project's host, that host's program and the project's folder; the answers
// are kept until a manifest is added, changed or removed, the front-end's links
// (`patina hosts link`) change, a setting changes, or the servers restart.
//
// One language client runs per host, `patina --host <id> lsp`, started when the first
// file of that host's projects opens, with a document selector limited to those
// projects' folders, so a file goes to exactly one server. When every project in the
// workspace has the same host, that one client takes every Patina file, as it did
// before there were hosts; otherwise a saved file in no project goes to none (see
// `plan`). A project whose host the front-end can't run (no program installed, a
// broken link) gets no server, and the front-end's own message says why, once a
// session, with buttons to fix it.
//
// The commands and tasks that make, check, run, build, watch and format a project,
// and update the toy's or Manifold's patina, are in commands.js; what they run is in
// actions.js.

'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');
const readline = require('readline');
const vscode = require('vscode');
const { LanguageClient, State, ErrorAction, CloseAction } = require('vscode-languageclient/node');
const F = require('./front');
const { contextKeys } = require('./actions');
const commands = require('./commands');

const { SETUP_URL, HOSTS_URL, INSTALL_URL } = F;
const OPEN_SETUP = 'Open editor setup';
const OPEN_SETTINGS = 'Open settings';
const SHOW_OUTPUT = 'Show output';
const LINK_BUILD = 'Link a build…';
const HOW_TO_INSTALL = 'How to install patina';

/** A start that fails sooner than this, saying it has no `lsp`, is a host program from before editor support. */
const QUICK_EXIT_MS = 10 * 1000;
/** How many of the server's last stderr lines a start failure keeps. */
const STDERR_KEPT = 20;
/** What a client's file watcher reports. */
const WATCHED = '**/{*.pta,patina.toml,mod.toml}';
/** How many `patina which` runs go at once. */
const WHICH_AT_ONCE = 6;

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

/** Each running server by its key (see `plan`). */
const servers = new Map();
/** `patina which`'s answer for each folder asked about, by the folder's `pathKey`: a promise. */
const answers = new Map();
/** The folders holding a `patina.toml` or `mod.toml` in the workspace, by `pathKey`. */
const candidates = new Map();
/** The projects the last `reconcile` knew, by their folder's `pathKey`: `{ root, host, ok, program, found, manifest }`. */
let known = new Map();
/** The keys of servers that failed to start: not started again until their key changes or a restart. */
const failed = new Set();
/** What the user has been told about this session (see `front.warningKey`). */
const warned = new Set();
/** Where each open Patina file went in the last `reconcile`, by URI. */
let routes = new Map();
/** The hosts whose program is being rebuilt (see `pauseHost`): no server runs for them until they are back. */
const paused = new Set();
/** The context keys last set, by name (see `updateContext`). */
const contextSet = new Map();
/** The front-end `patina.path` names, worked out once until the settings or the servers restart. */
let frontCache;
/** Whether the output panel has said `patina.server.extraArgs` is in its old form. */
let extraArgsTold = false;

/** The first workspace folder's path, if any. */
function firstFolder() {
  return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
}

/** The front-end: as `patina.path` names it (`configured`), and its absolute path (`command`), if found. */
function frontEnd() {
  if (!frontCache) {
    const configured = vscode.workspace.getConfiguration('patina').get('path') || 'patina';
    frontCache = { configured, command: F.findProgram(configured, { folder: firstFolder() }) };
  }
  return frontCache;
}

/** `patina which` runs waiting for a turn, and how many run now. */
const waiting = [];
let running = 0;

/** Run `job` when fewer than `WHICH_AT_ONCE` others run. */
function inTurn(job) {
  return new Promise((resolve, reject) => {
    const go = () => {
      running++;
      job()
        .then(resolve, reject)
        .finally(() => {
          running--;
          const next = waiting.shift();
          if (next) {
            next();
          }
        });
    };
    if (running < WHICH_AT_ONCE) {
      go();
    } else {
      waiting.push(go);
    }
  });
}

/** What `patina which` says of `dir`, asked once until the answers are forgotten (`forget`). */
function answerFor(dir) {
  const key = F.pathKey(dir);
  let got = answers.get(key);
  if (!got) {
    const front = frontEnd();
    got = inTurn(() => F.which(front.command, dir, { configured: front.configured })).then((answer) => {
      if (answer.ok) {
        output.info(`${dir}: the ${answer.host} project ${answer.project}, run by ${answer.program} (${answer.found})`);
      } else {
        output.info(`${dir}: ${answer.error} (${answer.kind})`);
      }
      return answer;
    });
    answers.set(key, got);
  }
  return got;
}

/** What `patina which` says of the folder of `p`, a file or a folder. */
function answerForPath(p) {
  let dir = p;
  try {
    if (!fs.statSync(p).isDirectory()) {
      dir = path.dirname(p);
    }
  } catch {
    dir = path.dirname(p);
  }
  return answerFor(dir);
}

/** Forget every answer and the front-end's path: they are asked again. */
function forget() {
  answers.clear();
  frontCache = undefined;
}

/**
 * Say that something stops a server starting, with the ways to fix it: `setting` is
 * the setting to open. Doesn't wait for an answer.
 */
function explain(message, setting = 'patina.path') {
  vscode.window.showErrorMessage(message, OPEN_SETUP, OPEN_SETTINGS, SHOW_OUTPUT).then(
    async (choice) => {
      if (choice === OPEN_SETUP) {
        await vscode.env.openExternal(vscode.Uri.parse(SETUP_URL));
      } else if (choice === OPEN_SETTINGS) {
        await vscode.commands.executeCommand('workbench.action.openSettings', setting);
      } else if (choice === SHOW_OUTPUT) {
        output.show(true);
      }
    },
    () => {}
  );
}

/** The label of each button `front.remedies` names, for `answer`. */
function buttonOf(remedy, answer) {
  switch (remedy) {
    case 'link':
      return LINK_BUILD;
    case 'manifest':
      return `Open ${path.basename(answer.manifest)}`;
    case 'setup':
      return OPEN_SETUP;
    case 'install':
      return HOW_TO_INSTALL;
    case 'settings':
      return OPEN_SETTINGS;
    default:
      return SHOW_OUTPUT;
  }
}

/** Do what the button `remedy` offers, for `answer`. */
async function remedy(which, answer) {
  switch (which) {
    case 'link':
      return linkBuild(answer.host);
    case 'manifest':
      return vscode.window.showTextDocument(vscode.Uri.file(answer.manifest));
    case 'setup':
      return vscode.env.openExternal(
        vscode.Uri.parse(answer.host || ['no-hosts', 'no-maker'].includes(answer.kind) ? HOSTS_URL : SETUP_URL)
      );
    case 'install':
      return vscode.env.openExternal(vscode.Uri.parse(INSTALL_URL));
    case 'settings':
      return vscode.commands.executeCommand('workbench.action.openSettings', 'patina.path');
    default:
      return output.show(true);
  }
}

/**
 * Show a failed `which` answer: the front-end's message and hint, with the buttons
 * that fix it. With `once`, only the first time this session for its host (or its
 * kind, when it names none). A missing or old front-end is an error, since nothing
 * works; a project's host that can't run is a warning. Resolves when it is answered.
 */
function tell(answer, { once = false } = {}) {
  const key = F.warningKey(answer);
  if (once && warned.has(key)) {
    return Promise.resolve(undefined);
  }
  warned.add(key);
  const text = F.message(answer);
  output.warn(answer.said ? `${text} It said: ${answer.said}` : text);
  const remedies = F.remedies(answer);
  const labels = remedies.map((r) => buttonOf(r, answer));
  const show = F.isFrontEndFailure(answer) ? vscode.window.showErrorMessage : vscode.window.showWarningMessage;
  return Promise.resolve(show(text, ...labels)).then(
    (choice) => {
      const i = labels.indexOf(choice);
      return i >= 0 ? remedy(remedies[i], answer) : undefined;
    },
    () => undefined
  );
}

/**
 * Link host `id` to a program (`patina hosts link <id> <file>`): `file`, else one the
 * user picks. Then the answers are asked again and that host's server starts; the
 * others are left running. Resolves to whether it linked.
 */
async function linkBuild(id, file) {
  const front = frontEnd();
  if (!front.command) {
    tell(F.readWhich({}, { configured: front.configured }));
    return false;
  }
  if (!file) {
    const picked = await vscode.window.showOpenDialog({
      title: `Patina: the ${id} host's program to link (patina-${id})`,
      openLabel: 'Link',
      canSelectFiles: true,
      canSelectFolders: false,
      canSelectMany: false,
      filters: process.platform === 'win32' ? { Programs: ['exe', 'cmd', 'bat'], 'All files': ['*'] } : undefined,
    });
    if (!picked || !picked.length) {
      return false;
    }
    file = picked[0].fsPath;
  }
  output.info(`Running ${front.command} hosts link ${id} ${file}`);
  const result = await F.link(front.command, id, file);
  if (!result.ok) {
    output.error(result.message);
    vscode.window.showErrorMessage(`Patina: \`patina hosts link ${id}\` failed: ${result.message}`, SHOW_OUTPUT).then(
      (choice) => (choice === SHOW_OUTPUT ? output.show(true) : undefined),
      () => {}
    );
    return false;
  }
  output.info(result.message);
  vscode.window.showInformationMessage(`Patina: ${result.message}.`);
  await linksChanged();
  return true;
}

/** The front-end's links changed: ask it again, and start what can start now. */
function linksChanged() {
  forget();
  failed.clear();
  return schedule();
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
function errorHandler(line) {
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
          `Patina: the language server (\`${line}\`) stopped ${stops.length} times in three minutes, so it is not started again. The Patina output panel shows what it said; run "Patina: Restart language server" to try again.`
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
 * Whether what a server printed before it stopped says its host's program has no
 * `lsp` command: it named `lsp` as a command it doesn't know, or printed a usage that
 * doesn't list `lsp`.
 */
function hasNoLsp(stderr) {
  const text = stderr.join('\n');
  if (/\b(no|unknown|unrecognized|invalid)\s+(sub)?command\b\W{0,3}lsp\b/i.test(text)) {
    return true;
  }
  return /^\s*usage:\s*patina\S*\b/im.test(text) && !/\blsp\b/.test(text);
}

/** `command` and `args` as one line to show. */
function display(command, args) {
  return [command, ...args].map((a) => (/[\s"]/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a)).join(' ');
}

/**
 * `patina.server.extraArgs`: the arguments added after `lsp`, by host id. The old form,
 * one list for every server, is not used, and the output panel says so once.
 */
function extraArgs(config) {
  const value = config.get('server.extraArgs');
  if (Array.isArray(value)) {
    if (value.length && !extraArgsTold) {
      extraArgsTold = true;
      output.warn(
        '"patina.server.extraArgs" is a list, which it no longer is: it is the arguments for each host by its id, such as { "manifold": ["--engine", "<checkout>"] }. The list is not used.'
      );
    }
    return {};
  }
  const out = {};
  if (value && typeof value === 'object') {
    for (const [host, args] of Object.entries(value)) {
      if (Array.isArray(args)) {
        out[host] = args.map(String);
      }
    }
  }
  return out;
}

/** A document filter for the Patina files under `dir`. */
function under(dir) {
  return { scheme: 'file', language: 'patina', pattern: { baseUri: vscode.Uri.file(dir).toString(), pattern: '**/*' } };
}

/** The documents a server takes (see `plan`). */
function selectorOf(spec) {
  if (spec.catchAll) {
    return [
      { scheme: 'file', language: 'patina' },
      { scheme: 'untitled', language: 'patina' },
    ];
  }
  return [...spec.roots.values()].sort().map(under);
}

/** The open Patina documents a server could take: saved files and untitled ones. */
function patinaDocuments() {
  return vscode.workspace.textDocuments.filter(
    (d) => d.languageId === 'patina' && (d.uri.scheme === 'file' || d.uri.scheme === 'untitled')
  );
}

/**
 * The servers the projects call for, by key, where each open Patina file goes, the
 * projects known, and the failures the open files met.
 *
 * Every folder holding a manifest, and every open file's folder, is asked about
 * (`answerFor`). A project is the folder an answer names; it is `ok` when the
 * front-end can run its host. One server runs per host with an `ok` project,
 * `patina --host <id> lsp` plus `patina.server.extraArgs[<id>]`, and takes that host's
 * projects (`roots`). Its key holds the front-end, the host, the host's program and
 * the arguments, so a link to another program, or other arguments, restart it. A
 * server is `needed` when an open file goes to it.
 *
 * When every project in the workspace is one host's, and each can run, that host's
 * server takes every file (`catchAll`): untitled files, and saved files in no
 * project, which are mostly a server's own (a host's prelude or a dependency's
 * surface, which a definition opens from a temporary folder). Otherwise such a file
 * goes to none (`loose`): the servers' selectors name folders, and naming each such
 * file would restart a server for it; and the other host's server must not be sent
 * those.
 *
 * A project inside another project's folder whose host differs would be matched by
 * both selectors; the two servers would both see its files.
 */
async function plan() {
  const front = frontEnd();
  const config = vscode.workspace.getConfiguration('patina');
  const docs = patinaDocuments();
  const dirs = new Map(candidates);
  for (const doc of docs) {
    if (doc.uri.scheme === 'file') {
      const dir = path.dirname(doc.uri.fsPath);
      dirs.set(F.pathKey(dir), dir);
    }
  }
  const got = new Map();
  await Promise.all(
    [...dirs].map(async ([key, dir]) => {
      got.set(key, await answerFor(dir));
    })
  );
  const projects = new Map();
  let problems = false;
  for (const answer of got.values()) {
    if (!answer.project) {
      continue;
    }
    if (!answer.ok) {
      problems = true;
    }
    if (!answer.host) {
      continue;
    }
    const key = F.pathKey(answer.project);
    const was = projects.get(key);
    if (!was || (answer.ok && !was.ok)) {
      projects.set(key, {
        root: answer.project,
        host: answer.host,
        ok: answer.ok,
        program: answer.program,
        found: answer.found,
        manifest: answer.manifest,
        answer,
      });
    }
  }
  const extra = extraArgs(config);
  const specs = new Map();
  const byHost = new Map();
  for (const project of projects.values()) {
    if (!project.ok) {
      continue;
    }
    let spec = byHost.get(project.host);
    if (!spec) {
      const args = ['--host', project.host, 'lsp', ...(extra[project.host] || [])];
      spec = {
        key: [F.pathKey(front.command), project.host, F.pathKey(project.program), ...args].join('\0'),
        host: project.host,
        command: front.command,
        program: project.program,
        found: project.found,
        args,
        roots: new Map(),
        needed: false,
      };
      byHost.set(project.host, spec);
      specs.set(spec.key, spec);
    }
    spec.roots.set(F.pathKey(project.root), project.root);
  }
  const hosts = new Set([...projects.values()].map((p) => p.host));
  const only = hosts.size === 1 && !problems ? byHost.get([...hosts][0]) : undefined;
  const next = new Map();
  const failures = [];
  for (const doc of docs) {
    const uri = doc.uri.toString();
    const answer = doc.uri.scheme === 'file' ? got.get(F.pathKey(path.dirname(doc.uri.fsPath))) : undefined;
    if (answer && answer.ok && answer.project) {
      const spec = byHost.get(answer.host);
      spec.needed = true;
      next.set(uri, {
        host: answer.host,
        root: answer.project,
        program: answer.program,
        found: answer.found,
        key: spec.key,
      });
    } else if (!answer || answer.kind === 'no-project') {
      // An untitled file, or a saved one in no project.
      if (only) {
        only.needed = true;
        next.set(uri, { host: undefined, root: undefined, program: only.program, found: only.found, key: only.key });
      } else {
        next.set(uri, { loose: true, answer });
      }
    } else {
      failures.push(answer);
      next.set(uri, { host: answer.host, root: answer.project, failure: answer });
    }
  }
  for (const spec of specs.values()) {
    spec.catchAll = spec === only;
    spec.selector = selectorOf(spec);
    spec.signature = JSON.stringify(spec.selector);
  }
  return { specs, routes: next, failures, projects };
}

/** What a server serves, for the output panel. */
function describe(spec) {
  if (spec.catchAll) {
    return 'every Patina file';
  }
  return `the ${spec.host} projects in ${[...spec.roots.values()].sort().join(', ')}`;
}

/** Start the server `spec` describes. Says why when it can't. */
async function startServer(spec) {
  const { command, args } = spec;
  const line = display(path.basename(command), args);
  const run = F.executable(command, args);
  const handler = errorHandler(line);
  const heard = listener();
  const files = spec.catchAll
    ? [vscode.workspace.createFileSystemWatcher(WATCHED)]
    : [...spec.roots.values()].map((root) =>
        vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(vscode.Uri.file(root), WATCHED))
      );
  const server = { ...spec, client: undefined, watchers: files, sent: new Set() };
  const next = new PatinaClient(
    'patina',
    `Patina (${spec.host})`,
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
  output.info(`Starting ${display(command, args)} for ${describe(spec)}: the ${spec.host} host's program is ${spec.program} (${spec.found})`);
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
        `Patina: the ${spec.host} host's program (${spec.program}) has no \`lsp\` command, so it was built before editor support. Update it.`
      );
    } else {
      const said = heard.stderr.filter((l) => l.trim()).slice(-3).join(' / ');
      explain(
        `Patina: \`${line}\` did not start: ${said || reason}. The Patina output panel shows the details.`,
        'patina.server.extraArgs'
      );
    }
  } finally {
    next.starting = false;
  }
}

/** Stop `server`'s client and its file watchers. */
async function stopServer(server) {
  servers.delete(server.key);
  const client = server.client;
  if (client && client.state !== State.Stopped) {
    try {
      await client.stop();
    } catch {
      // Already gone.
    }
  }
  for (const w of server.watchers) {
    w.dispose();
  }
}

/**
 * Bring the running servers in line with the settings, the projects and the open
 * files: stop each server no longer called for, restart each whose documents changed,
 * start each an open file needs, and say once a session what stops the others.
 */
async function reconcile() {
  const { specs, routes: next, failures, projects } = await plan();
  const restart = new Set();
  for (const server of [...servers.values()]) {
    const spec = specs.get(server.key);
    if (!spec || spec.signature !== server.signature) {
      if (spec) {
        restart.add(spec.key);
        output.info(`Restarting the ${server.host} server for the projects it serves now.`);
      } else {
        output.info(`Stopping the ${server.host} server: no open file needs it as it was.`);
      }
      await stopServer(server);
    }
  }
  routes = next;
  known = projects;
  for (const spec of specs.values()) {
    if ((spec.needed || restart.has(spec.key)) && !servers.has(spec.key) && !failed.has(spec.key) && !paused.has(spec.host)) {
      await startServer(spec);
    }
  }
  for (const answer of failures) {
    tell(answer, { once: true });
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

/** Stop every server and start what the open files need again, asking the front-end afresh. */
function restartAll() {
  queue = queue
    .then(async () => {
      for (const server of [...servers.values()]) {
        await stopServer(server);
      }
      failed.clear();
      forget();
      // A missing or old front-end is said again: the restart asks for it.
      for (const key of [...warned]) {
        if (key.startsWith(`kind:${F.NO_FRONT_END}`) || key.startsWith(`kind:${F.OLD_FRONT_END}`)) {
          warned.delete(key);
        }
      }
      await reconcile();
    })
    .catch((e) => {
      output.error(`Restarting the servers failed: ${e && e.message ? e.message : e}`);
    });
  return queue;
}

/**
 * Stop the server of host `id`, and start none for it until `resumeHost(id)`: for a
 * host program about to be replaced, which Windows can't do while it runs. Resolves
 * to how many it stopped.
 */
function pauseHost(id) {
  paused.add(id);
  let stopped = 0;
  queue = queue
    .then(async () => {
      for (const server of [...servers.values()]) {
        if (server.host === id) {
          output.info(`Stopping the ${id} server while its program is replaced.`);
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

/** Start what the open files need of host `id` again, asking the front-end afresh (see `pauseHost`). */
function resumeHost(id) {
  paused.delete(id);
  for (const k of [...failed]) {
    if (k.split('\0')[1] === id) {
      failed.delete(k);
    }
  }
  forget();
  return schedule();
}

/** Set the context keys the menus read: the active file's host and the projects' actions. */
function updateContext() {
  const doc = vscode.window.activeTextEditor?.document;
  const route = doc && doc.languageId === 'patina' ? routes.get(doc.uri.toString()) : undefined;
  const keys = contextKeys(known.values(), route?.host);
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

/** The lines of the status item's tooltip that say where a file's server comes from. */
function where(route) {
  const lines = [];
  if (route.host) {
    lines.push(`Host: ${route.host}`);
  }
  if (route.program) {
    lines.push(`Program: ${route.program} (${F.foundText(route.found)})`);
  }
  lines.push(route.root ? `Project: ${route.root}` : 'Project: none; the file is in no project');
  return lines;
}

/** Show which host serves the active file, in the status bar. */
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
  const server = serverOf(doc.uri);
  status.command = 'patina.showActions';
  let lines;
  if (!route) {
    status.text = `$(sync~spin) Patina: ${label}`;
    lines = ['Asking patina which host serves this file.'];
  } else if (route.loose) {
    status.text = `$(circle-slash) Patina: ${label}`;
    lines = [
      ...where(route),
      "Not checked: in a workspace whose projects aren't all one host's, a file outside every project goes to no server. Move it into a project's folder.",
    ];
  } else if (route.failure) {
    status.text = `$(warning) Patina: ${label}`;
    lines = [...where(route), `No server: ${F.message(route.failure).replace(/^Patina: /, '')}`];
  } else if (server && server.client && server.client.isRunning()) {
    status.text = `Patina: ${label}`;
    lines = [...where(route), `Server: ${display('patina', server.args)}, running`];
  } else if (route.host && paused.has(route.host)) {
    status.text = `$(sync~spin) Patina: ${label}`;
    lines = [...where(route), "Server: stopped while the host's program is rebuilt; it starts again when that is done."];
  } else if (route.key !== undefined && failed.has(route.key)) {
    status.text = `$(error) Patina: ${label}`;
    lines = [...where(route), "Server: it did not start; the Patina output panel says why."];
  } else {
    status.text = `$(sync~spin) Patina: ${label}`;
    lines = [...where(route), 'Server: starting.'];
  }
  status.tooltip = `${lines.join('\n')}\n\nClick for the Patina commands.`;
  status.show();
}

/** Every folder in the workspace holding a manifest, found once at the start. */
async function scan() {
  const manifests = await vscode.workspace.findFiles(
    '**/{mod.toml,patina.toml}',
    '**/{node_modules,target,.git}/**',
    5000
  );
  for (const uri of manifests) {
    const dir = path.dirname(uri.fsPath);
    candidates.set(F.pathKey(dir), dir);
  }
}

/** A manifest made, changed or removed: every answer is asked again, since any may be its. */
function manifestChanged(uri) {
  const dir = path.dirname(uri.fsPath);
  const key = F.pathKey(dir);
  const held = ['mod.toml', 'patina.toml'].some((name) => {
    try {
      return fs.statSync(path.join(dir, name)).isFile();
    } catch {
      return false;
    }
  });
  if (held) {
    candidates.set(key, dir);
  } else {
    candidates.delete(key);
  }
  forget();
  schedule();
}

/** Watch the front-end's links file (`hosts.toml`), which a terminal's `patina hosts link` changes. */
function watchLinks() {
  const dir = F.configDir(process.env);
  if (!dir) {
    return { dispose() {} };
  }
  const file = path.join(dir, 'hosts.toml');
  const changed = (now, before) => {
    if (now.mtimeMs !== before.mtimeMs || now.size !== before.size) {
      output.info(`${file} changed: asking patina again which program runs each host.`);
      linksChanged();
    }
  };
  fs.watchFile(file, { interval: 1000, persistent: false }, changed);
  return {
    dispose() {
      fs.unwatchFile(file, changed);
    },
  };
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
    watchLinks(),
    vscode.commands.registerCommand('patina.restartServer', restartAll),
    vscode.commands.registerCommand('patina.showOutput', () => output.show(true)),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration('patina.path')) {
        forget();
        schedule();
      } else if (e.affectsConfiguration('patina.server')) {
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
    projects: () => [...known.values()],
    resolve: answerForPath,
    whichHost: (id) => {
      const front = frontEnd();
      return F.which(front.command, os.homedir(), { configured: front.configured, host: id });
    },
    front: frontEnd,
    pause: pauseHost,
    resume: resumeHost,
    tell,
    linkBuild,
    explain,
    executable: F.executable,
    routeOf: (uri) => routes.get(uri.toString()),
  });
  // A project "New project…" made, opened in this window: show its script.
  const made = commands.showMade(context).catch(() => undefined);
  queue = queue.then(scan).catch((e) => {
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
    /** Each running server: its host, command line, host program, folders, client, and the files sent to it. */
    get servers() {
      return [...servers.values()].map((s) => ({
        host: s.host,
        command: s.command,
        args: s.args,
        program: s.program,
        found: s.found,
        roots: [...s.roots.values()],
        catchAll: s.catchAll,
        client: s.client,
        sent: [...s.sent],
      }));
    },
    /**
     * Where `uri`'s file went: its host, project folder and host program, the
     * front-end that runs its server (`command`), or why it went to none (`failure`,
     * the kind of `which`'s answer, or `loose`: in no project).
     */
    route(uri) {
      const route = routes.get(uri.toString());
      if (!route) {
        return undefined;
      }
      return {
        host: route.host,
        root: route.root,
        program: route.program,
        found: route.found,
        failure: route.failure ? route.failure.kind : undefined,
        loose: !!route.loose,
        command: serverOf(uri)?.command,
      };
    },
    /** What `patina which` answered for a folder (asked now if it wasn't). */
    which: answerFor,
    /** The status bar item's text, tooltip and command. */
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
    /** "New project…", resolving to what it made (`{ folder, host, file, opened }`), if anything. */
    newProject: actions.newProject,
    /** The script a project just made leaves for the window that opens it to show, if any. */
    get madePending() {
      return context.globalState.get(commands.MADE_KEY);
    },
    /** Resolves to the script this window showed at its start, of a project just made, if any. */
    made() {
      return made;
    },
  };
}

async function deactivate() {
  for (const server of [...servers.values()]) {
    await stopServer(server);
  }
}

module.exports = { activate, deactivate, hasNoLsp };
