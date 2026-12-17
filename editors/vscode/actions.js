// What the extension's commands and tasks run: each action's command line (always
// through the `patina` front-end, which picks the host), which hosts have it, which
// patina-lang checkout the toy's `patina-toy` was built in, the installer's command
// line, and the context keys the menus read. Plain Node, with no `vscode`, so
// tests/actions.js runs it directly.

'use strict';

const fs = require('fs');
const path = require('path');
const { samePath } = require('./front');

/** Manifold's host id: its projects are mods, with a `mod.toml`. */
const MANIFOLD = 'manifold';
/** The toy host's id. */
const TOY = 'toy';

/** The task type the extension provides, as `tasks.json` names it. */
const TASK_TYPE = 'patina';

/**
 * The actions on a project, in the order the menus list them. `hosts` lists the hosts
 * whose `patina` has the command; none means every host. `title` is the command's
 * title, `verb` what the task's name starts with.
 */
const PROJECT_ACTIONS = {
  check: { command: 'patina.check', title: 'Check project', verb: 'check' },
  run: { command: 'patina.run', title: 'Run project', verb: 'run', hosts: [TOY] },
  build: { command: 'patina.build', title: 'Build mod', verb: 'build', hosts: [MANIFOLD] },
  watch: { command: 'patina.watch', title: 'Watch mod', verb: 'watch', hosts: [MANIFOLD], background: true },
  fmt: { command: 'patina.fmt', title: 'Format project', verb: 'fmt' },
};

/** The actions that update a `patina`, which take no project. */
const UPDATE_ACTIONS = {
  'update-toy': { command: 'patina.updateToy', title: 'Update the toy patina', host: TOY },
  'update-manifold': { command: 'patina.updateManifold', title: "Update Manifold's patina", host: MANIFOLD },
};

/** The actions whose output the problem matchers read. */
const MATCHED = new Set(['check', 'build', 'run']);

/** Each host's form of a diagnostic, as a problem matcher reads it. */
const MATCHERS = { [TOY]: ['$patina'], [MANIFOLD]: ['$patina-manifold'] };

/**
 * The problem matchers a task of `action` on a `host` project gets: the toy's one-line
 * form, Manifold's two-line one, or both for another host (or one not known yet).
 */
function problemMatchersFor(action, host) {
  if (!MATCHED.has(action)) {
    return [];
  }
  return MATCHERS[host] || ['$patina', '$patina-manifold'];
}

/** Whether `host`'s `patina` has `action`. */
function hostHas(host, action) {
  const a = PROJECT_ACTIONS[action];
  if (!a) {
    return false;
  }
  return !a.hosts || a.hosts.includes(host);
}

/** The project actions `host`'s `patina` has, in menu order. */
function actionsFor(host) {
  return Object.keys(PROJECT_ACTIONS).filter((a) => hostHas(host, a));
}

/** Why `host`'s project has no `action`, in a sentence that says what to use instead. */
function whyNot(host, action) {
  if (action === 'run') {
    return host === MANIFOLD
      ? "Manifold mods have no `patina run`: a mod runs in the game. Use \"Patina: Build mod\" or \"Patina: Watch mod\"."
      : `\`patina run\` is the toy's: a \`${host}\` project has no run here.`;
  }
  const what = action === 'build' ? 'Build mod' : 'Watch mod';
  return `"Patina: ${what}" is for Manifold mods (a folder with a \`mod.toml\`); this is a \`${host}\` project.`;
}

/**
 * The arguments of `patina <action>` for the project in `root`: `check`, `build`,
 * `watch` and `fmt` take the folder; `run` takes it and, when `ticks` is a count,
 * `--ticks <ticks>`. `patina.server.extraArgs` is for `lsp` alone and is never added.
 */
function argsFor(action, root, ticks) {
  if (!PROJECT_ACTIONS[action]) {
    throw new Error(`no Patina action \`${action}\``);
  }
  const args = [action, root];
  if (action === 'run' && ticks !== undefined && ticks !== null && ticks !== '') {
    args.push('--ticks', String(ticks));
  }
  return args;
}

/** A tick count as typed: a whole number of at least 1, else undefined. */
function parseTicks(text) {
  const t = String(text ?? '').trim();
  if (!/^\d+$/.test(t)) {
    return undefined;
  }
  const n = Number(t);
  return n >= 1 && Number.isSafeInteger(n) ? n : undefined;
}

/** Whether `dir` holds an entry `name` (a file or a folder: a worktree's `.git` is a file). */
function has(dir, name) {
  try {
    fs.statSync(path.join(dir, name));
    return true;
  } catch {
    return false;
  }
}

/**
 * The patina-lang checkout the toy's `patina-toy` was built in: the nearest folder above the
 * binary holding both a `Cargo.toml` and a `.git` (a folder, or a worktree's file).
 * The binary's links are followed first. Undefined when no folder above it has both.
 */
function findCheckout(binary) {
  let file = path.resolve(binary);
  try {
    file = fs.realpathSync(file);
  } catch {
    // Missing: walk up from the path as given.
  }
  let dir = path.dirname(file);
  for (;;) {
    if (has(dir, 'Cargo.toml') && has(dir, '.git')) {
      return dir;
    }
    const up = path.dirname(dir);
    if (up === dir) {
      return undefined;
    }
    dir = up;
  }
}

/** Whether the checkout `dir` is patina-lang's: it has the toy's crate, which the update builds. */
function isPatinaLang(dir) {
  return has(dir, path.join('crates', 'patina-toy', 'Cargo.toml'));
}

/** The `patina-toy` a `cargo build -p patina-toy` writes in the checkout `dir`, on `platform`. */
function builtToy(dir, platform = process.platform) {
  return path.join(dir, 'target', 'debug', platform === 'win32' ? 'patina-toy.exe' : 'patina-toy');
}

/**
 * Whether "Update the toy patina" offers to link the build it made: the toy's program
 * wasn't found through a link, the build is there, and it isn't the program already
 * run. `toy` is `patina --host toy which`'s answer.
 */
function offersLink(toy, built, exists = fs.existsSync, same = samePath) {
  return !!toy && toy.found !== 'link' && exists(built) && !same(toy.program, built);
}

/**
 * The steps of "Update the toy patina", each run in the checkout: a fast-forward pull,
 * never a merge or a reset, then the toy's `patina-toy` built. `git` and `cargo` are the
 * commands to run (a test gives a fake cargo).
 */
function updateToySteps({ git = 'git', cargo = 'cargo' } = {}) {
  return [
    { command: git, args: ['pull', '--ff-only'] },
    { command: cargo, args: ['build', '-p', 'patina-toy', '--bin', 'patina-toy'] },
  ];
}

/** Where Manifold's installers are. */
const INSTALL_PS1 = 'https://docs.manifold.quest/patina/install.ps1';
const INSTALL_SH = 'https://docs.manifold.quest/patina/install.sh';

/** The command line that reruns Manifold's installer on `platform` (`process.platform`). */
function installerCommand(platform) {
  if (platform === 'win32') {
    return {
      command: 'powershell',
      args: ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', `irm ${INSTALL_PS1} | iex`],
    };
  }
  return { command: '/bin/sh', args: ['-c', `curl -fsSL ${INSTALL_SH} | sh`] };
}

/** A diagnostic's location in the toy's form: `path:line:col CODE message`. */
const TOY_LOCATION = /^(\S.*?):(\d+):(\d+) (P\d+ .*)$/;
/** A diagnostic's location in Manifold's form: `  --> path:line:col`. */
const MANIFOLD_LOCATION = /^(\s*-->\s+)(.+?):(\d+):(\d+)(\s*)$/;

/** `file` from `root`, with `/` between its parts: as it is when it is already absolute. */
function fromRoot(root, file) {
  if (path.isAbsolute(file) || /^[A-Za-z]:[\\/]/.test(file)) {
    return file;
  }
  return `${root.replace(/\\/g, '/').replace(/\/$/, '')}/${file.replace(/\\/g, '/')}`;
}

/**
 * `line` of a `patina` command's output with a diagnostic's path made absolute: both
 * builds name a file from its project's folder (`scripts/a.pta:3:9`), and the problem
 * matchers can't know which project a task ran on. Other lines are as they were.
 */
function absolutize(line, root) {
  let m = TOY_LOCATION.exec(line);
  if (m) {
    return `${fromRoot(root, m[1])}:${m[2]}:${m[3]} ${m[4]}`;
  }
  m = MANIFOLD_LOCATION.exec(line);
  if (m) {
    return `${m[1]}${fromRoot(root, m[2])}:${m[3]}:${m[4]}${m[5]}`;
  }
  return line;
}

/**
 * The ways a folder's path may be spelt in a `resourcePath` context key: as given, and
 * with a Windows drive letter in either case.
 */
function spellings(p) {
  const out = new Set([p]);
  const m = /^([A-Za-z]):(.*)$/.exec(p);
  if (m) {
    out.add(m[1].toLowerCase() + ':' + m[2]);
    out.add(m[1].toUpperCase() + ':' + m[2]);
  }
  return [...out];
}

/**
 * The context keys the menus read, from the known projects and the active file's
 * host (undefined: no Patina file, or one in no project):
 *
 * - `patina.activeHost`: that host, or `''`;
 * - `patina.activeHas.<action>`: whether the active file's project has the action;
 * - `patina.has.<action>`: whether some project in the workspace has it;
 * - `patina.folders.<action>`: the folders of the projects that have it, by path
 *   (`resourcePath in patina.folders.check` in a `when` clause);
 * - `patina.hasToy`, `patina.hasManifold`: whether some project is the toy's, or a mod.
 */
function contextKeys(projects, activeHost) {
  const keys = { 'patina.activeHost': activeHost || '' };
  const all = [...projects];
  for (const action of Object.keys(PROJECT_ACTIONS)) {
    keys[`patina.activeHas.${action}`] = activeHost !== undefined && hostHas(activeHost, action);
    const folders = {};
    for (const p of all) {
      if (hostHas(p.host, action)) {
        for (const s of spellings(p.root)) {
          folders[s] = true;
        }
      }
    }
    keys[`patina.folders.${action}`] = folders;
    keys[`patina.has.${action}`] = Object.keys(folders).length > 0;
  }
  keys['patina.hasToy'] = all.some((p) => p.host === TOY);
  keys['patina.hasManifold'] = all.some((p) => p.host === MANIFOLD);
  return keys;
}

/** A project's name in a task's name: its folder from the workspace folder, else its folder's name. */
function projectLabel(root, workspaceRoot) {
  if (workspaceRoot) {
    const rel = path.relative(workspaceRoot, root);
    if (!rel) {
      return path.basename(root);
    }
    if (!rel.startsWith('..') && !path.isAbsolute(rel)) {
      return rel.replace(/\\/g, '/');
    }
  }
  return path.basename(root);
}

/** A task's name: `check counter`, `run counter for 5 ticks`. */
function taskName(action, label, ticks) {
  const verb = PROJECT_ACTIONS[action].verb;
  return ticks ? `${verb} ${label} for ${ticks} tick${ticks === 1 ? '' : 's'}` : `${verb} ${label}`;
}

/**
 * The `project` of a task's definition as a folder: an absolute path as it is, a
 * relative one from `base` (the task's workspace folder). Undefined when none is given.
 */
function projectFolder(project, base) {
  if (typeof project !== 'string' || !project.trim()) {
    return undefined;
  }
  const p = project.trim();
  return path.isAbsolute(p) || !base ? path.resolve(p) : path.resolve(base, p);
}

module.exports = {
  MANIFOLD,
  TOY,
  TASK_TYPE,
  PROJECT_ACTIONS,
  UPDATE_ACTIONS,
  INSTALL_PS1,
  INSTALL_SH,
  problemMatchersFor,
  hostHas,
  actionsFor,
  whyNot,
  argsFor,
  parseTicks,
  findCheckout,
  isPatinaLang,
  updateToySteps,
  builtToy,
  offersLink,
  installerCommand,
  absolutize,
  spellings,
  contextKeys,
  projectLabel,
  taskName,
  projectFolder,
};
