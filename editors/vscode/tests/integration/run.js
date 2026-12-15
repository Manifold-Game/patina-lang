// Run the extension inside a real VS Code: download a build into `.vscode-test`, open
// a project in it with `patina.path` set, and run tests/integration/suite in its
// extension host. Four configurations, each in its own VS Code:
//
// - toy: a copy of hosts/toy/examples/counter, served by the toy's `patina`
//   (PATINA_BIN, else the repository's target/debug/patina: build it with
//   `cargo build -p patina-toy --bin patina`). Required. Runs extension.test.js.
// - manifold: a copy of a Manifold mod (PATINA_MANIFOLD_MOD), served by a Manifold
//   release's `patina` (PATINA_MANIFOLD_BIN), each defaulting to the owner's desktop
//   paths below. Runs extension.test.js.
// - mixed: a workspace of two folders, a copy of that mod and a copy of the counter,
//   with `patina.path` set to Manifold's `patina` and `patina.hosts.toy` to the toy's,
//   and a .pta file beside them in no project. Runs mixed.test.js.
// - mixed-unset: the same with no `patina.hosts.toy`. Runs mixed.test.js too.
//
// Each configuration that needs Manifold's `patina` or mod is skipped, with a
// message, when either is missing.
//
// Usage: node tests/integration/run.js [<version> ...]
//
// The versions default to the oldest VS Code `engines.vscode` allows and `stable`.
// VS Code opens a window while the tests run; it uses its own user data and
// extensions folders under `.vscode-test`, with every other extension off, so your
// own VS Code is untouched.

'use strict';

const fs = require('fs');
const path = require('path');
const { downloadAndUnzipVSCode, runTests } = require('@vscode/test-electron');

const HERE = __dirname;
const EXTENSION = path.resolve(HERE, '..', '..');
const REPO = path.resolve(EXTENSION, '..', '..');
const CACHE = path.join(EXTENSION, '.vscode-test');
const EXE = process.platform === 'win32' ? '.exe' : '';

/** The Manifold release's `patina` and a Manifold mod to open, on the owner's desktop. */
const MANIFOLD_BIN =
  'E:/manifold-worktrees/patina-play/release-win/stage/patina-0.1.0-preview.3-x86_64-pc-windows-msvc/bin/patina.exe';
const MANIFOLD_MOD = 'E:/manifold-worktrees/pm-release/bench/browser-calls/patina-callee';

/** The oldest version `engines.vscode` allows, as `^x.y.z` names it. */
function pinned() {
  const range = require(path.join(EXTENSION, 'package.json')).engines.vscode;
  const m = /^\^?(\d+\.\d+\.\d+)$/.exec(range);
  if (!m) {
    throw new Error(`engines.vscode is ${range}: name a version to test with`);
  }
  return m[1];
}

/**
 * The body of the script the tests open, under `kind` (the toy's `actor`, Manifold's
 * `component`): one mistake (`prnt`, P0208), and a line `patina fmt` lays out
 * differently (`var count=0`). The toy's is crates/patina-toy/tests/lsp.rs's.
 */
function script(kind) {
  return `${kind} Hello {
    var count=0

    on tick {
        count += 1
        print("tick {count}")
    }

    fn greet() {
        prnt("hello")
    }
}
`;
}

/**
 * The configurations the suites run in: which suite, what to open, which `patina`
 * serves it, and, for extension.test.js, how a bad argument to `patina lsp` is
 * refused. `needs` lists the files that must exist, each with how to get it.
 */
function configurations() {
  const toyBin = path.resolve(process.env.PATINA_BIN || path.join(REPO, 'target', 'debug', `patina${EXE}`));
  const toyProject = path.join(REPO, 'hosts', 'toy', 'examples', 'counter');
  const manifoldBin = path.resolve(process.env.PATINA_MANIFOLD_BIN || MANIFOLD_BIN);
  const manifoldMod = process.env.PATINA_MANIFOLD_MOD || MANIFOLD_MOD;
  const toyNeeds = [[toyBin, 'build it with `cargo build -p patina-toy --bin patina`, or set PATINA_BIN']];
  const manifoldNeeds = [
    [manifoldBin, "set PATINA_MANIFOLD_BIN to a Manifold release's bin/patina"],
    [manifoldMod, 'set PATINA_MANIFOLD_MOD to a Manifold mod'],
  ];
  const mixed = (name, hosts) => ({
    name,
    suite: 'mixed.test.js',
    needs: [...toyNeeds, ...manifoldNeeds],
    required: false,
    setup: (dir) => mixedWorkspace(dir, { toyBin, toyProject, manifoldBin, manifoldMod, hosts }),
    env: {
      PATINA_TEST_BIN: toyBin,
      PATINA_TEST_MANIFOLD_BIN: manifoldBin,
      PATINA_TEST_HOSTS_SET: hosts ? '1' : '',
    },
  });
  return [
    {
      name: 'toy',
      suite: 'extension.test.js',
      needs: toyNeeds,
      required: true,
      setup: (dir) => workspace(dir, { bin: toyBin, project: toyProject, script: script('actor') }),
      env: {
        PATINA_TEST_BIN: toyBin,
        PATINA_TEST_HOST: 'toy',
        PATINA_TEST_BAD_ARG: '--engine',
        PATINA_TEST_REFUSED: "doesn't take `--engine`",
      },
    },
    {
      name: 'manifold',
      suite: 'extension.test.js',
      needs: manifoldNeeds,
      required: false,
      setup: (dir) =>
        workspace(dir, { bin: manifoldBin, project: manifoldMod, script: script('component') }),
      env: {
        PATINA_TEST_BIN: manifoldBin,
        PATINA_TEST_HOST: 'manifold',
        PATINA_TEST_BAD_ARG: '--bogus',
        PATINA_TEST_REFUSED: 'unknown argument `--bogus`',
      },
    },
    mixed('mixed', true),
    mixed('mixed-unset', false),
  ];
}

/** A patina from before editor support: it has no `lsp`, and says so on stderr. */
function fakeOldPatina(dir) {
  fs.mkdirSync(dir, { recursive: true });
  if (process.platform === 'win32') {
    const file = path.join(dir, 'old-patina.cmd');
    fs.writeFileSync(
      file,
      '@echo off\r\necho patina: the toy host has no command `%1`: it has check, build, run and interface 1>&2\r\nexit /b 2\r\n'
    );
    return file;
  }
  const file = path.join(dir, 'old-patina');
  fs.writeFileSync(
    file,
    '#!/bin/sh\necho "patina: the toy host has no command \\`$1\\`: it has check, build, run and interface" >&2\nexit 2\n'
  );
  fs.chmodSync(file, 0o755);
  return file;
}

/** A fresh copy of `project` in `dir`, with `script` as scripts/hello.pta. */
function copyProject(project, dir, script) {
  fs.rmSync(dir, { recursive: true, force: true });
  fs.cpSync(project, dir, {
    recursive: true,
    filter: (src) => !['target', '.vscode'].includes(path.basename(src)),
  });
  fs.mkdirSync(path.join(dir, 'scripts'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'scripts', 'hello.pta'), script);
}

/** A fresh copy of `config`'s project, with scripts/hello.pta and `patina.path` set: the folder to open. */
function workspace(dir, config) {
  copyProject(config.project, dir, config.script);
  fs.mkdirSync(path.join(dir, '.vscode'), { recursive: true });
  fs.writeFileSync(
    path.join(dir, '.vscode', 'settings.json'),
    JSON.stringify({ 'patina.path': config.bin }, null, 2) + '\n'
  );
  return dir;
}

/**
 * A workspace of two folders, `mod` (a copy of the Manifold mod) and `toy` (a copy of
 * the counter), each with scripts/hello.pta, `patina.path` set to Manifold's `patina`
 * and, when `hosts`, `patina.hosts.toy` to the toy's. Also a copy of the toy's
 * `patina` in `bin`, for a second toy command line. The .code-workspace file to open.
 */
function mixedWorkspace(dir, { toyBin, toyProject, manifoldBin, manifoldMod, hosts }) {
  fs.rmSync(dir, { recursive: true, force: true });
  copyProject(manifoldMod, path.join(dir, 'mod'), script('component'));
  copyProject(toyProject, path.join(dir, 'toy'), script('actor'));
  fs.mkdirSync(path.join(dir, 'bin'), { recursive: true });
  fs.copyFileSync(toyBin, path.join(dir, 'bin', `toy-patina${EXE}`));
  const settings = { 'patina.path': manifoldBin };
  if (hosts) {
    settings['patina.hosts'] = { toy: toyBin };
  }
  // A file in no project.
  fs.writeFileSync(path.join(dir, 'scratch.pta'), script('actor'));
  const file = path.join(dir, 'mixed.code-workspace');
  fs.writeFileSync(
    file,
    JSON.stringify({ folders: [{ path: 'mod' }, { path: 'toy' }], settings }, null, 2) + '\n'
  );
  return file;
}

async function main() {
  const versions = process.argv.slice(2).length ? process.argv.slice(2) : [pinned(), 'stable'];
  // The Manifold release finds its own SDK; an engine checkout would override it.
  delete process.env.PATINA_MANIFOLD_ENGINE;
  const old = fakeOldPatina(path.join(CACHE, 'fake'));
  const configs = [];
  // PATINA_TEST_ONLY=<name>,<name> runs only those configurations.
  const only = (process.env.PATINA_TEST_ONLY || '').split(',').filter(Boolean);
  for (const config of configurations()) {
    if (only.length && !only.includes(config.name)) {
      continue;
    }
    const missing = config.needs.filter(([file]) => !fs.existsSync(file));
    if (!missing.length) {
      configs.push(config);
    } else if (config.required) {
      throw new Error(`the ${config.name} configuration: no ${missing[0][0]}: ${missing[0][1]}`);
    } else {
      console.log(
        `SKIPPED: the ${config.name} configuration: ${missing.map(([file, how]) => `no ${file} (${how})`).join('; ')}`
      );
    }
  }
  for (const version of versions) {
    const vscodeExecutablePath = await downloadAndUnzipVSCode({ version, cachePath: CACHE });
    for (const config of configs) {
      console.log(`\n== VS Code ${version}, ${config.name}: ${config.suite} ==`);
      const run = path.join(CACHE, `run-${version}-${config.name}`);
      const userData = path.join(run, 'user-data');
      const extensions = path.join(run, 'extensions');
      fs.rmSync(run, { recursive: true, force: true });
      const open = config.setup(path.join(run, 'project'));
      fs.mkdirSync(extensions, { recursive: true });
      await runTests({
        vscodeExecutablePath,
        extensionDevelopmentPath: EXTENSION,
        extensionTestsPath: path.join(HERE, 'suite', 'index.js'),
        launchArgs: [
          open,
          '--disable-extensions',
          '--disable-gpu',
          '--disable-workspace-trust',
          '--skip-welcome',
          '--skip-release-notes',
          `--user-data-dir=${userData}`,
          `--extensions-dir=${extensions}`,
        ],
        extensionTestsEnv: {
          ...config.env,
          PATINA_TEST_SUITE: config.suite,
          PATINA_TEST_OLD: old,
        },
      });
    }
  }
}

main().catch((e) => {
  console.error(e && e.stack ? e.stack : e);
  process.exit(1);
});
