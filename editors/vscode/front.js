// The `patina` front-end, as the extension runs it: finding the program `patina.path`
// names, running it, and reading its answers (`patina which --json`, `patina hosts
// --json`, `patina hosts link`, `patina new`). The front-end decides which host a project is and which program runs that
// host; the extension asks it and never works either out itself. Plain Node, with no
// `vscode`, so tests/front.js runs it directly.
//
// docs/hosts.md, section 6, is what the front-end answers.

'use strict';

const cp = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

/** The editor setup page, and its sections on hosts and on installing the front-end. */
const SETUP_URL = 'https://patinalang.org/book/editor-setup.html';
const HOSTS_URL = `${SETUP_URL}#one-patina-for-every-host`;
const INSTALL_URL = `${SETUP_URL}#install-the-patina-command`;

/** How long one run of the front-end (`which`, `hosts link`) may take. */
const RUN_MS = 20 * 1000;
/** How long `patina new` may take: a host may do more than write two files. */
const NEW_MS = 120 * 1000;

/** The kinds of answer that mean `patina.path` is no front-end: none there, or one from before `which`. */
const NO_FRONT_END = 'no-front-end';
const OLD_FRONT_END = 'old-front-end';

/** How a host's program was found, as a person reads it (`which`'s `found`). */
const FOUND = {
  link: 'linked with `patina hosts link`',
  sibling: 'beside patina',
  path: 'on the PATH',
};

/** `found` as a person reads it. */
function foundText(found) {
  return FOUND[found] || found || 'found';
}

/** `p` as a key that two spellings of one path share: case folded where paths ignore case. */
function pathKey(p) {
  const full = path.resolve(p);
  return process.platform === 'win32' || process.platform === 'darwin' ? full.toLowerCase() : full;
}

/** Whether `a` and `b` name the same path. */
function samePath(a, b) {
  return !!a && !!b && pathKey(a) === pathKey(b);
}

/** `p` with `~` and `${workspaceFolder}` (`folder`) filled in. */
function expand(p, folder, home = os.homedir()) {
  let out = String(p).trim();
  if (out === '~' || out.startsWith('~/') || out.startsWith('~\\')) {
    out = path.join(home, out.slice(1));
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
function withExtensions(file, env = process.env) {
  const candidates = [file];
  if (process.platform === 'win32' && !path.extname(file)) {
    for (const ext of (env.PATHEXT || '.EXE;.CMD;.BAT;.COM').split(';')) {
      if (ext) {
        candidates.push(file + ext.toLowerCase());
      }
    }
  }
  return candidates.find(runnable);
}

/**
 * The program `configured` (`patina.path`) names, as an absolute path: a bare name is
 * looked up on the `PATH`, a relative path is read from `folder` (the first workspace
 * folder). Undefined when there is none.
 */
function findProgram(configured, { folder, env = process.env } = {}) {
  const given = expand(configured || 'patina', folder);
  if (!given) {
    return undefined;
  }
  if (!given.includes('/') && !given.includes('\\')) {
    for (const dir of (env.PATH || '').split(path.delimiter)) {
      if (dir) {
        const found = withExtensions(path.join(dir, given), env);
        if (found) {
          return found;
        }
      }
    }
    return undefined;
  }
  const full = path.isAbsolute(given) || !folder ? path.resolve(given) : path.resolve(folder, given);
  return withExtensions(full, env);
}

/** `s` as one argument of a `cmd.exe` command line. */
function cmdQuote(s) {
  return /^[\w\-.:\\/=@+,]+$/.test(s) ? s : `"${s.replace(/"/g, '""')}"`;
}

/**
 * How to run `command` with `args`. Node runs a Windows `.cmd` or `.bat` only through
 * a shell, which reads the command line itself: it is given whole, quoted here.
 */
function executable(command, args, env = process.env) {
  const options = { env };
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
 * Run the front-end `command` with `args` in `cwd`: `{ code, stdout, stderr }`, with
 * `error` when it couldn't be started or didn't finish in `ms`.
 */
function runFront(command, args, { cwd, env = process.env, ms = RUN_MS } = {}) {
  return new Promise((resolve) => {
    const run = executable(command, args, env);
    let stdout = '';
    let stderr = '';
    let child;
    try {
      child = cp.spawn(run.command, run.args, { ...run.options, cwd: cwd || os.homedir(), windowsHide: true });
    } catch (e) {
      resolve({ code: undefined, stdout, stderr, error: e });
      return;
    }
    let done = false;
    const finish = (result) => {
      if (!done) {
        done = true;
        clearTimeout(timer);
        resolve({ stdout, stderr, ...result });
      }
    };
    const timer = setTimeout(() => {
      child.kill();
      finish({ code: undefined, error: new Error(`it did not answer in ${Math.round(ms / 1000)} seconds`) });
    }, ms);
    child.stdout.setEncoding('utf8');
    child.stderr.setEncoding('utf8');
    child.stdout.on('data', (d) => (stdout += d));
    child.stderr.on('data', (d) => (stderr += d));
    child.on('error', (e) => finish({ code: undefined, error: e }));
    child.on('close', (code, signal) => finish({ code: code ?? (signal ? 130 : 1) }));
  });
}

/** The last line of `text` that is a JSON object, parsed; undefined when none is. */
function lastJson(text) {
  const lines = String(text || '').split(/\r?\n/).reverse();
  for (const line of lines) {
    const t = line.trim();
    if (t.startsWith('{')) {
      try {
        const value = JSON.parse(t);
        if (value && typeof value === 'object' && !Array.isArray(value)) {
          return value;
        }
      } catch {
        // Not JSON: an older program's text.
      }
    }
  }
  return undefined;
}

/**
 * The answer `which` gave, from what the front-end `program` (as `configured` names
 * it) printed: `{ ok: true, host, program, project, manifest, found }`, or `{ ok:
 * false, kind, error, hint, host, project, manifest, notes }` (docs/hosts.md, section
 * 6). Two kinds are the extension's own: `no-front-end`, when there is no program to
 * run or it wouldn't start, and `old-front-end`, when it ran but doesn't know `which`
 * (a host's own program from before the front-end, such as Manifold's preview.5
 * `patina`).
 */
function readWhich(run, { configured, program }) {
  const name = program || configured || 'patina';
  if (!program) {
    return noFrontEnd(configured, undefined);
  }
  if (run.error && run.code === undefined) {
    if (run.error.code === 'ENOENT' || run.error.code === 'EACCES') {
      return noFrontEnd(configured, run.error.message);
    }
    return failure('io', `\`${name} which\` failed: ${run.error.message}`);
  }
  const json = lastJson(run.stdout);
  if (json && typeof json.host === 'string' && run.code === 0 && typeof json.program === 'string') {
    return {
      ok: true,
      host: json.host,
      program: json.program,
      project: json.project || undefined,
      manifest: json.manifest || undefined,
      found: json.found,
    };
  }
  if (json && typeof json.error === 'string' && typeof json.kind === 'string') {
    return {
      ok: false,
      kind: json.kind,
      error: json.error,
      hint: json.hint || undefined,
      host: json.host || undefined,
      project: json.project || undefined,
      manifest: json.manifest || undefined,
      notes: Array.isArray(json.notes) ? json.notes : [],
    };
  }
  return {
    configured: name,
    ...failure(
      OLD_FRONT_END,
      `\`${name}\` doesn't know \`patina which\`: it is a patina from before the front-end, so the editor can't ask it which host serves a project`,
      'install the patina front-end: Manifold\'s installer puts it on your PATH, or run `cargo install --path crates/patina-cli` in a patina-lang checkout; or set "patina.path" to it'
    ),
    said: said(run),
  };
}

/** The last line of `text` that is a JSON list, parsed; undefined when none is. */
function lastJsonList(text) {
  const lines = String(text || '').split(/\r?\n/).reverse();
  for (const line of lines) {
    const t = line.trim();
    if (t.startsWith('[')) {
      try {
        const value = JSON.parse(t);
        if (Array.isArray(value)) {
          return value;
        }
      } catch {
        // Not JSON.
      }
    }
  }
  return undefined;
}

/** The first two non-empty lines a run printed (stderr, else stdout), for a message. */
function said(run) {
  return String(run.stderr || run.stdout || '')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean)
    .slice(0, 2)
    .join(' / ');
}

/**
 * The hosts `patina hosts --json` found, from what the front-end `program` (as
 * `configured` names it) printed: `{ ok: true, hosts }`, each host `{ id, version,
 * program, found, manifests, usage, error }` (docs/hosts.md, section 6), `error` set
 * for a program found that can't be run; or a failure as `readWhich` gives one: no
 * front-end, or one from before `patina hosts --json` (`old-front-end`).
 */
function readHosts(run, { configured, program }) {
  const name = program || configured || 'patina';
  if (!program) {
    return noFrontEnd(configured, undefined);
  }
  if (run.error && run.code === undefined) {
    if (run.error.code === 'ENOENT' || run.error.code === 'EACCES') {
      return noFrontEnd(configured, run.error.message);
    }
    return failure('io', `\`${name} hosts --json\` failed: ${run.error.message}`);
  }
  const list = run.code === 0 ? lastJsonList(run.stdout) : undefined;
  if (list) {
    const strings = (v) => (Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []);
    const found = list
      .filter((h) => h && typeof h === 'object' && typeof h.id === 'string')
      .map((h) => ({
        id: h.id,
        version: typeof h.version === 'string' ? h.version : undefined,
        program: typeof h.program === 'string' ? h.program : undefined,
        found: h.found,
        manifests: strings(h.manifests),
        usage: strings(h.usage),
        error: typeof h.error === 'string' && h.error ? h.error : undefined,
      }));
    return { ok: true, hosts: found };
  }
  return {
    configured: name,
    ...failure(
      OLD_FRONT_END,
      `\`${name}\` doesn't know \`patina hosts --json\`: it is a patina from before \`patina new\`, so the editor can't ask it which hosts make projects`,
      'update the patina front-end: Manifold\'s installer puts it on your PATH, or run `cargo install --path crates/patina-cli` in a patina-lang checkout; or set "patina.path" to it'
    ),
    said: said(run),
  };
}

/** Ask the front-end `program` which hosts it can find (`patina hosts --json`): see `readHosts`. */
async function hosts(program, { configured, env } = {}) {
  if (!program) {
    return noFrontEnd(configured, undefined);
  }
  const run = await runFront(program, ['hosts', '--json'], { env });
  return readHosts(run, { configured, program });
}

/** Whether `host` (one of `hosts`'s) makes projects: it runs, and a line of its usage starts with `new`. */
function makesProjects(host) {
  return !!host && !host.error && host.usage.some((line) => line.trim().split(/\s+/)[0] === 'new');
}

/**
 * Why there is no host to make a project with, among `found` (`hosts`'s list): a
 * failure as `readWhich` gives one, of kind `no-hosts` (none found that runs) or
 * `no-maker` (none of them has `new`).
 */
function noMaker(found) {
  const running = found.filter((h) => !h.error);
  if (!running.length) {
    return failure(
      'no-hosts',
      'patina found no host to make a project with',
      'install one: the toy with `cargo install --path crates/patina-toy` in a patina-lang checkout, or Manifold\'s with its installer; or name a built one with `patina hosts link <id> <path>`'
    );
  }
  const ids = running.map((h) => h.id).join(', ');
  return failure(
    'no-maker',
    `none of the hosts patina found (${ids}) can make projects: none has a \`new\` command`,
    'update them: a host built before `patina new` has none'
  );
}

/** The front-end's command line that makes a project in `folder` with host `id`. */
function newArgs(folder, id) {
  return ['new', folder, '--host', id];
}

/**
 * What `patina new` did, from its run: `{ ok, code, output, said }`, `output`
 * everything it printed and `said` its first lines (what went wrong, when it failed),
 * for a message.
 */
function readNew(run) {
  const output = `${run.stdout || ''}${run.stderr || ''}`.trim() || (run.error ? run.error.message : '');
  return {
    ok: run.code === 0,
    code: run.code,
    output,
    said: (said(run) || output).replace(/^patina: /, ''),
  };
}

/**
 * Make a project in `folder` with host `id` (`patina new <folder> --host <id>`, run in
 * the folder's parent): see `readNew`.
 */
async function newProject(program, folder, id, { env, ms = NEW_MS } = {}) {
  return readNew(await runFront(program, newArgs(folder, id), { cwd: path.dirname(folder), env, ms }));
}

/** Whether `file` is a file that is there. */
function isFile(file) {
  try {
    return fs.statSync(file).isFile();
  } catch {
    return false;
  }
}

/**
 * The file to show in a project just made at `folder`: its `scripts/main.pta`, else
 * the first `.pta` file under it (by path), else its manifest; undefined when none is
 * there.
 */
function madeScript(folder) {
  const main = path.join(folder, 'scripts', 'main.pta');
  if (isFile(main)) {
    return main;
  }
  const found = [];
  const walk = (dir, depth) => {
    let entries = [];
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    entries.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    for (const e of entries) {
      const full = path.join(dir, e.name);
      if (e.isDirectory() && depth < 4 && !['target', 'node_modules', '.git'].includes(e.name)) {
        walk(full, depth + 1);
      } else if (e.isFile() && e.name.endsWith('.pta')) {
        found.push(full);
      }
    }
  };
  walk(folder, 0);
  if (found.length) {
    return found[0];
  }
  return ['patina.toml', 'mod.toml'].map((m) => path.join(folder, m)).find(isFile);
}

/** The answer when `configured` names no program that runs. */
function noFrontEnd(configured, why) {
  const named = configured || 'patina';
  const where = named.includes('/') || named.includes('\\') ? '' : ' on the PATH';
  return {
    configured: named,
    ...failure(
      NO_FRONT_END,
      `no \`${named}\` command was found${where}${why ? ` (${why})` : ''}`,
      'install the patina front-end: Manifold\'s installer puts it on your PATH, or run `cargo install --path crates/patina-cli` in a patina-lang checkout; or set "patina.path" to it'
    ),
  };
}

function failure(kind, error, hint) {
  return { ok: false, kind, error, hint, host: undefined, project: undefined, manifest: undefined, notes: [] };
}

/**
 * Ask the front-end `program` which host serves `dir` (`patina which <dir> --json`),
 * or with `host`, where host `host`'s program is (`patina --host <host> which <dir>
 * --json`). `configured` is how `patina.path` names it, for messages.
 */
async function which(program, dir, { configured, host, env } = {}) {
  if (!program) {
    return noFrontEnd(configured, undefined);
  }
  const args = [...(host ? ['--host', host] : []), 'which', dir, '--json'];
  const run = await runFront(program, args, { cwd: dir, env });
  return readWhich(run, { configured, program });
}

/**
 * Link host `id` to `file` (`patina hosts link <id> <file>`): `{ ok, message }`,
 * `message` what the front-end said.
 */
async function link(program, id, file, { env } = {}) {
  const run = await runFront(program, ['hosts', 'link', id, file], { cwd: path.dirname(file), env });
  const said = `${run.stdout}${run.stderr}`.trim() || (run.error ? run.error.message : '');
  return { ok: run.code === 0, message: said };
}

/**
 * The buttons a failed `which` answer offers, in order, by what each does:
 * `link` (pick a built program and `patina hosts link` it), `manifest` (open the
 * project's manifest), `setup` (the editor setup page), `install` (how to install the
 * front-end), `settings` (`patina.path`), `output` (the output panel).
 */
function remedies(answer) {
  switch (answer.kind) {
    case 'not-installed':
    case 'broken-link':
    case 'not-a-host':
    case 'protocol':
    case 'loop':
      return answer.host ? ['link', 'setup'] : ['setup'];
    case 'no-host-named':
    case 'bad-host-id':
    case 'ambiguous':
      return answer.manifest ? ['manifest', 'setup'] : ['setup'];
    case 'no-hosts':
    case 'no-maker':
      return ['setup'];
    case NO_FRONT_END:
    case OLD_FRONT_END:
      return ['install', 'settings'];
    default:
      return ['output', 'setup'];
  }
}

/** Whether a failed answer is about `patina.path` itself rather than one project's host. */
function isFrontEndFailure(answer) {
  return !answer.ok && (answer.kind === NO_FRONT_END || answer.kind === OLD_FRONT_END);
}

/**
 * What a failed answer is about, for "once a session": the host it names, else its
 * kind (and for a manifest's own mistake, which manifest).
 */
function warningKey(answer) {
  if (answer.host) {
    return `host:${answer.host}`;
  }
  if (answer.manifest && ['no-host-named', 'bad-host-id', 'ambiguous'].includes(answer.kind)) {
    return `kind:${answer.kind}:${pathKey(answer.manifest)}`;
  }
  if (isFrontEndFailure(answer)) {
    return `kind:${answer.kind}:${answer.configured || ''}`;
  }
  return `kind:${answer.kind}`;
}

/** A failed answer as one message: what went wrong, then what to do. */
function message(answer) {
  const head = answer.error.replace(/[.\s]+$/, '');
  const hint = answer.hint ? ` ${capitalise(answer.hint.replace(/[.\s]+$/, ''))}.` : '';
  return `Patina: ${head}.${hint}`;
}

function capitalise(s) {
  return s ? s[0].toUpperCase() + s.slice(1) : s;
}

/**
 * The folder the front-end keeps `hosts.toml` (its links) in, as docs/hosts.md says
 * and the front-end works it out: `PATINA_HOME`, else the per-user configuration
 * folder's `patina`. Undefined when there is none.
 */
function configDir(env = process.env, platform = process.platform) {
  if (env.PATINA_HOME) {
    return env.PATINA_HOME;
  }
  let base;
  if (platform === 'win32') {
    base = env.APPDATA;
  } else if (platform === 'darwin') {
    base = env.HOME && path.join(env.HOME, 'Library', 'Application Support');
  } else {
    base = env.XDG_CONFIG_HOME || (env.HOME && path.join(env.HOME, '.config'));
  }
  return base ? path.join(base, 'patina') : undefined;
}

module.exports = {
  SETUP_URL,
  HOSTS_URL,
  INSTALL_URL,
  NO_FRONT_END,
  OLD_FRONT_END,
  FOUND,
  foundText,
  pathKey,
  samePath,
  expand,
  findProgram,
  executable,
  runFront,
  lastJson,
  readWhich,
  which,
  readHosts,
  hosts,
  makesProjects,
  noMaker,
  newArgs,
  readNew,
  newProject,
  madeScript,
  link,
  remedies,
  isFrontEndFailure,
  warningKey,
  message,
  configDir,
};
