// Run the extension inside a real VS Code: download a build into `.vscode-test`, open
// a project in it with `patina.path` set, and run tests/integration/suite in its
// extension host. Two configurations, each in its own VS Code:
//
// - toy: a copy of hosts/toy/examples/counter, served by the toy's `patina`
//   (PATINA_BIN, else the repository's target/debug/patina: build it with
//   `cargo build -p patina-toy --bin patina`). Required.
// - manifold: a copy of a Manifold mod (PATINA_MANIFOLD_MOD), served by a Manifold
//   release's `patina` (PATINA_MANIFOLD_BIN), each defaulting to the owner's desktop
//   paths below. Skipped, with a message, when either is missing.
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
  'E:/manifold-worktrees/patina-play/release-win/stage/patina-0.1.0-preview.1-x86_64-pc-windows-msvc/bin/patina.exe';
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
 * The servers the suite runs against: what to open, which `patina`, and how a bad
 * argument to `patina lsp` is refused.
 */
function configurations() {
  return [
    {
      name: 'toy',
      bin: path.resolve(process.env.PATINA_BIN || path.join(REPO, 'target', 'debug', `patina${EXE}`)),
      missing: 'build it with `cargo build -p patina-toy --bin patina`, or set PATINA_BIN',
      required: true,
      project: path.join(REPO, 'hosts', 'toy', 'examples', 'counter'),
      script: script('actor'),
      badArg: '--engine',
      refused: "doesn't take `--engine`",
    },
    {
      name: 'manifold',
      bin: path.resolve(process.env.PATINA_MANIFOLD_BIN || MANIFOLD_BIN),
      missing: 'set PATINA_MANIFOLD_BIN to a Manifold release\'s bin/patina',
      required: false,
      project: process.env.PATINA_MANIFOLD_MOD || MANIFOLD_MOD,
      script: script('component'),
      badArg: '--bogus',
      refused: 'unknown argument `--bogus`',
    },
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

/** A fresh copy of `config`'s project, with scripts/hello.pta and `patina.path` set. */
function workspace(dir, config) {
  fs.rmSync(dir, { recursive: true, force: true });
  fs.cpSync(config.project, dir, {
    recursive: true,
    filter: (src) => !['target', '.vscode'].includes(path.basename(src)),
  });
  fs.mkdirSync(path.join(dir, 'scripts'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'scripts', 'hello.pta'), config.script);
  fs.mkdirSync(path.join(dir, '.vscode'), { recursive: true });
  fs.writeFileSync(
    path.join(dir, '.vscode', 'settings.json'),
    JSON.stringify({ 'patina.path': config.bin }, null, 2) + '\n'
  );
}

async function main() {
  const versions = process.argv.slice(2).length ? process.argv.slice(2) : [pinned(), 'stable'];
  // The Manifold release finds its own SDK; an engine checkout would override it.
  delete process.env.PATINA_MANIFOLD_ENGINE;
  const old = fakeOldPatina(path.join(CACHE, 'fake'));
  const configs = [];
  for (const config of configurations()) {
    if (fs.existsSync(config.bin) && fs.existsSync(config.project)) {
      configs.push(config);
    } else if (config.required) {
      throw new Error(`no ${config.name} patina at ${config.bin}: ${config.missing}`);
    } else {
      console.log(
        `SKIPPED: the ${config.name} configuration: no patina at ${config.bin} or no project at ${config.project} (${config.missing})`
      );
    }
  }
  for (const version of versions) {
    const vscodeExecutablePath = await downloadAndUnzipVSCode({ version, cachePath: CACHE });
    for (const config of configs) {
      console.log(`\n== VS Code ${version}, ${config.name}: ${config.bin} ==`);
      const run = path.join(CACHE, `run-${version}-${config.name}`);
      const folder = path.join(run, 'project');
      const userData = path.join(run, 'user-data');
      const extensions = path.join(run, 'extensions');
      fs.rmSync(run, { recursive: true, force: true });
      workspace(folder, config);
      fs.mkdirSync(extensions, { recursive: true });
      await runTests({
        vscodeExecutablePath,
        extensionDevelopmentPath: EXTENSION,
        extensionTestsPath: path.join(HERE, 'suite', 'index.js'),
        launchArgs: [
          folder,
          '--disable-extensions',
          '--disable-gpu',
          '--disable-workspace-trust',
          '--skip-welcome',
          '--skip-release-notes',
          `--user-data-dir=${userData}`,
          `--extensions-dir=${extensions}`,
        ],
        extensionTestsEnv: {
          PATINA_TEST_BIN: config.bin,
          PATINA_TEST_OLD: old,
          PATINA_TEST_BAD_ARG: config.badArg,
          PATINA_TEST_REFUSED: config.refused,
        },
      });
    }
  }
}

main().catch((e) => {
  console.error(e && e.stack ? e.stack : e);
  process.exit(1);
});
