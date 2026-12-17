// Run the extension inside a real VS Code: download a build into `.vscode-test`, open
// a project in it with `patina.path` set to a `patina` front-end, and run
// tests/integration/suite in its extension host. Each configuration runs in its own
// VS Code, with its own scratch bin folder holding the front-end and the host programs
// it should find beside it, and its own PATINA_HOME, so neither the person's own
// patina links nor anything on their PATH is used:
//
// - toy: a copy of hosts/toy/examples/counter, with the front-end and `patina-toy`
//   side by side. Required. Runs extension.test.js.
// - manifold: a copy of a Manifold mod, with the front-end and `patina-manifold` side
//   by side. Runs extension.test.js.
// - mixed: a workspace of two folders, a copy of that mod and a copy of the counter,
//   and a .pta file beside them in no project, with the front-end, `patina-toy` and
//   `patina-manifold` side by side; `patina.path` is the only setting. Runs
//   mixed.test.js, which also links another `patina-toy` while VS Code is open.
// - toy-not-installed: the same workspace with no `patina-toy` anywhere the front-end
//   looks: the warning shows, offers "Link a build…", and linking starts the toy's
//   server without restarting Manifold's. Runs mixed.test.js too.
// - no-front-end: the counter, with `patina.path` naming no file: the message says how
//   to install the front-end, and setting it starts the server. Runs nofront.test.js.
// - toy-commands: the counter again, for commands.test.js: the commands and tasks on a
//   toy project, and "Update the toy patina" against a throwaway git repository (never
//   patina-lang itself) with a fake cargo, the toy linked to the throwaway checkout's
//   `patina-toy` with `patina hosts link`.
// - manifold-commands: the mod, for commands.test.js on a Manifold mod.
// - new-project: a folder holding no project, with the front-end and `patina-toy` side
//   by side: "New project…" makes a toy project with no pick of host. Runs
//   newproject.test.js.
// - new-project-two: the same with `patina-other` beside them too, a stand-in host
//   that makes projects of its own: "New project…" asks which host. Runs
//   newproject.test.js.
//
// The programs: the front-end is PATINA_FRONT_BIN, else the repository's
// target/debug/patina; the toy's is PATINA_BIN, else target/debug/patina-toy (build
// both with `cargo build -p patina-cli -p patina-toy`). Manifold's is a
// `patina-manifold` made here: with PATINA_MANIFOLD_BIN set, a wrapper that passes
// everything to that real `patina-manifold`; else a stand-in that answers `--describe`
// as Manifold's host and passes every other command to a Manifold release's own
// `patina` (PATINA_MANIFOLD_PREVIEW, defaulting to the owner's preview.5 below), which
// is from before the front-end. A configuration that needs Manifold is skipped, with
// a message, when neither is there.
//
// The mod is a minimal one made here (`mod.toml` and one script), unless
// PATINA_MANIFOLD_MOD names another.
//
// Usage: node tests/integration/run.js [<version> ...]
//
// The versions default to the oldest VS Code `engines.vscode` allows and `stable`.
// PATINA_TEST_ONLY=<name>,<name> runs only those configurations. VS Code opens a
// window while the tests run; it uses its own user data and extensions folders under
// `.vscode-test`, with every other extension off, so your own VS Code is untouched.

'use strict';

const cp = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { downloadAndUnzipVSCode, runTests } = require('@vscode/test-electron');

const HERE = __dirname;
const EXTENSION = path.resolve(HERE, '..', '..');
const REPO = path.resolve(EXTENSION, '..', '..');
const CACHE = path.join(EXTENSION, '.vscode-test');
const WINDOWS = process.platform === 'win32';
const EXE = WINDOWS ? '.exe' : '';
/** A script's extension, for the programs made here. */
const SCRIPT = WINDOWS ? '.cmd' : '';

/** A Manifold release's own `patina`, from before the front-end, on the owner's desktop. */
const MANIFOLD_PREVIEW =
  'E:/manifold-worktrees/patina-play/release-win/stage/patina-0.1.0-preview.5-x86_64-pc-windows-msvc/bin/patina.exe';

/** The programs under test. */
const FRONT_BIN = path.resolve(process.env.PATINA_FRONT_BIN || path.join(REPO, 'target', 'debug', `patina${EXE}`));
const TOY_BIN = path.resolve(process.env.PATINA_BIN || path.join(REPO, 'target', 'debug', `patina-toy${EXE}`));
/** A real `patina-manifold`, when one is given; else the stand-in runs `MANIFOLD_PREVIEW`. */
const MANIFOLD_REAL = process.env.PATINA_MANIFOLD_BIN ? path.resolve(process.env.PATINA_MANIFOLD_BIN) : undefined;
const MANIFOLD_OLD = path.resolve(process.env.PATINA_MANIFOLD_PREVIEW || MANIFOLD_PREVIEW);

/** What the stand-in says to `--describe`. */
const STAND_IN_DESCRIBE = '{"patina-host":1,"id":"manifold","version":"stand-in","manifests":["mod.toml"],"usage":[]}';

/** What the stand-in second host, `patina-other`, says to `--describe`. */
const OTHER_DESCRIBE =
  '{"patina-host":1,"id":"other","version":"other 1","manifests":["other.toml"],"usage":["new PATH","check DIR"]}';

/**
 * Write `patina-other` into `dir`: a stand-in host that makes projects. `new <folder>`
 * makes the folder with `other.toml` and `src/start.pta`, and refuses one that is there.
 * The program's path.
 */
function otherProgram(dir) {
  const file = path.join(dir, `patina-other${SCRIPT}`);
  if (WINDOWS) {
    fs.writeFileSync(
      file,
      [
        '@echo off',
        'if "%~1"=="--describe" (',
        `  echo ${OTHER_DESCRIBE}`,
        '  exit /b 0',
        ')',
        'if not "%~1"=="new" (',
        '  echo patina: the other host has no command %1 1>&2',
        '  exit /b 2',
        ')',
        'if exist "%~2" (',
        '  echo patina: %~2 is there already 1>&2',
        '  exit /b 2',
        ')',
        'mkdir "%~2\\src" || exit /b 1',
        'echo [package]> "%~2\\other.toml"',
        'echo // The first script of the other host.> "%~2\\src\\start.pta"',
        'echo made the other project in %~2',
        'exit /b 0',
        '',
      ].join('\r\n')
    );
  } else {
    fs.writeFileSync(
      file,
      [
        '#!/bin/sh',
        'if [ "$1" = "--describe" ]; then',
        `  echo '${OTHER_DESCRIBE}'`,
        '  exit 0',
        'fi',
        'if [ "$1" != "new" ]; then',
        '  echo "patina: the other host has no command $1" >&2',
        '  exit 2',
        'fi',
        'if [ -e "$2" ]; then',
        '  echo "patina: $2 is there already" >&2',
        '  exit 2',
        'fi',
        'mkdir -p "$2/src" || exit 1',
        'echo "[package]" > "$2/other.toml"',
        'echo "// The other host\'s first script." > "$2/src/start.pta"',
        'echo "made the other project in $2"',
        '',
      ].join('\n')
    );
    fs.chmodSync(file, 0o755);
  }
  return file;
}

/** A minimal Manifold mod in `dir`: a `mod.toml` and one clean script. Returns `dir`. */
function minimalMod(dir) {
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(path.join(dir, 'scripts'), { recursive: true });
  fs.writeFileSync(
    path.join(dir, 'mod.toml'),
    [
      '[package]',
      'id = "hello-mod"',
      'name = "hello-mod"',
      'version = "0.1.0"',
      'sdk = "0.2"',
      'side = "both"',
      'kind = "game-module"',
      'wasm = "hello_mod.component.wasm"',
      'data_format = 1',
      '',
    ].join('\n')
  );
  fs.writeFileSync(
    path.join(dir, 'scripts', 'greeter.pta'),
    'component Greeter {\n    on tick {\n        print("hi")\n    }\n}\n'
  );
  return dir;
}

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
 * Write `patina-manifold` into `dir`: a wrapper of the real one (MANIFOLD_REAL), else
 * the stand-in, which answers `--describe` itself and runs `MANIFOLD_OLD` for the rest.
 * The program's path.
 */
function manifoldProgram(dir) {
  const file = path.join(dir, `patina-manifold${SCRIPT}`);
  if (WINDOWS) {
    const lines = ['@echo off'];
    if (!MANIFOLD_REAL) {
      lines.push('if "%~1"=="--describe" (', `  echo ${STAND_IN_DESCRIBE}`, '  exit /b 0', ')');
    }
    lines.push(`"${MANIFOLD_REAL || MANIFOLD_OLD}" %*`, 'exit /b %ERRORLEVEL%', '');
    fs.writeFileSync(file, lines.join('\r\n'));
  } else {
    const lines = ['#!/bin/sh'];
    if (!MANIFOLD_REAL) {
      lines.push('if [ "$1" = "--describe" ]; then', `  echo '${STAND_IN_DESCRIBE}'`, '  exit 0', 'fi');
    }
    lines.push(`exec '${MANIFOLD_REAL || MANIFOLD_OLD}' "$@"`, '');
    fs.writeFileSync(file, lines.join('\n'));
    fs.chmodSync(file, 0o755);
  }
  return file;
}

/**
 * A scratch bin folder `dir` holding the front-end and, side by side with it, the
 * host programs asked for: `toy` (a copy of `patina-toy`) and `manifold` (see
 * `manifoldProgram`). Each found as the front-end's sibling. The front-end's path.
 */
function binFolder(dir, { toy = false, manifold = false, other = false } = {}) {
  fs.mkdirSync(dir, { recursive: true });
  const front = path.join(dir, `patina${EXE}`);
  fs.copyFileSync(FRONT_BIN, front);
  if (toy) {
    fs.copyFileSync(TOY_BIN, path.join(dir, `patina-toy${EXE}`));
  }
  if (manifold) {
    manifoldProgram(dir);
  }
  if (other) {
    otherProgram(dir);
  }
  return front;
}

/** Run the front-end `front` with `args` and PATINA_HOME `home`, as a person would in a terminal. */
function frontEnd(front, home, ...args) {
  return cp.execFileSync(front, args, {
    env: { ...process.env, PATINA_HOME: home },
    encoding: 'utf8',
    stdio: 'pipe',
  });
}

/**
 * The configurations the suites run in: which suite, what to open (`setup(run)`, given
 * the configuration's own folder, returns it), and the environment its tests read.
 * `needs` lists the files that must exist, each with how to get it.
 */
function configurations() {
  const toyProject = path.join(REPO, 'hosts', 'toy', 'examples', 'counter');
  const manifoldMod = process.env.PATINA_MANIFOLD_MOD || minimalMod(path.join(CACHE, 'manifold-mod'));
  const programNeeds = [
    [FRONT_BIN, 'build it with `cargo build -p patina-cli -p patina-toy`, or set PATINA_FRONT_BIN'],
    [TOY_BIN, 'build it with `cargo build -p patina-cli -p patina-toy`, or set PATINA_BIN'],
  ];
  const manifoldNeeds = [
    MANIFOLD_REAL
      ? [MANIFOLD_REAL, 'PATINA_MANIFOLD_BIN names no file']
      : [MANIFOLD_OLD, "set PATINA_MANIFOLD_BIN to a patina-manifold, or PATINA_MANIFOLD_PREVIEW to a Manifold release's bin/patina"],
    [manifoldMod, 'set PATINA_MANIFOLD_MOD to a Manifold mod'],
  ];
  const mixed = (name, toyInstalled) => ({
    name,
    suite: 'mixed.test.js',
    needs: [...programNeeds, ...manifoldNeeds],
    required: false,
    setup(run, env) {
      const front = binFolder(path.join(run, 'bin'), { toy: toyInstalled, manifold: true });
      // A second build of the toy, to link while VS Code is open.
      const builds = path.join(run, 'builds');
      fs.mkdirSync(builds, { recursive: true });
      const build = path.join(builds, `patina-toy${EXE}`);
      fs.copyFileSync(TOY_BIN, build);
      Object.assign(env, {
        PATINA_TEST_FRONT: front,
        PATINA_TEST_TOY_INSTALLED: toyInstalled ? '1' : '',
        PATINA_TEST_TOY_PROGRAM: toyInstalled ? path.join(run, 'bin', `patina-toy${EXE}`) : '',
        PATINA_TEST_TOY_BUILD: build,
        PATINA_TEST_MANIFOLD_PROGRAM: path.join(run, 'bin', `patina-manifold${SCRIPT}`),
      });
      return mixedWorkspace(path.join(run, 'project'), { front, toyProject, manifoldMod });
    },
  });
  const newProject = (name, other) => ({
    name,
    suite: 'newproject.test.js',
    needs: programNeeds,
    required: true,
    setup(run, env) {
      const front = binFolder(path.join(run, 'bin'), { toy: true, other });
      const made = path.join(run, 'made');
      fs.mkdirSync(made, { recursive: true });
      Object.assign(env, {
        PATINA_TEST_FRONT: front,
        PATINA_TEST_HOSTS: other ? 'other,toy' : 'toy',
        PATINA_TEST_MADE: made,
      });
      return emptyWorkspace(path.join(run, 'project'), front);
    },
  });
  return [
    {
      name: 'toy',
      suite: 'extension.test.js',
      needs: programNeeds,
      required: true,
      setup(run, env) {
        const front = binFolder(path.join(run, 'bin'), { toy: true });
        Object.assign(env, {
          PATINA_TEST_FRONT: front,
          PATINA_TEST_PROGRAM: path.join(run, 'bin', `patina-toy${EXE}`),
          PATINA_TEST_HOST: 'toy',
          PATINA_TEST_BAD_ARG: '--engine',
          PATINA_TEST_REFUSED: "doesn't take `--engine`",
        });
        return workspace(path.join(run, 'project'), { front, project: toyProject, script: script('actor') });
      },
    },
    {
      name: 'manifold',
      suite: 'extension.test.js',
      needs: [...programNeeds, ...manifoldNeeds],
      required: false,
      setup(run, env) {
        const front = binFolder(path.join(run, 'bin'), { manifold: true });
        Object.assign(env, {
          PATINA_TEST_FRONT: front,
          PATINA_TEST_PROGRAM: path.join(run, 'bin', `patina-manifold${SCRIPT}`),
          PATINA_TEST_HOST: 'manifold',
          PATINA_TEST_BAD_ARG: '--bogus',
          PATINA_TEST_REFUSED: 'unknown argument `--bogus`',
        });
        return workspace(path.join(run, 'project'), { front, project: manifoldMod, script: script('component') });
      },
    },
    mixed('mixed', true),
    mixed('toy-not-installed', false),
    {
      name: 'no-front-end',
      suite: 'nofront.test.js',
      needs: programNeeds,
      required: true,
      setup(run, env) {
        const front = binFolder(path.join(run, 'bin'), { toy: true });
        const nowhere = path.join(run, 'no-such-folder', `patina${EXE}`);
        Object.assign(env, { PATINA_TEST_FRONT: front, PATINA_TEST_NOWHERE: nowhere });
        return workspace(path.join(run, 'project'), { front: nowhere, project: toyProject, script: script('actor') });
      },
    },
    {
      name: 'toy-commands',
      suite: 'commands.test.js',
      needs: programNeeds,
      required: true,
      setup(run, env) {
        // The front-end alone: the toy is linked, to the throwaway checkout's build.
        const front = binFolder(path.join(run, 'bin'));
        const linked = path.join(OUTSIDE, 'update', 'checkout', 'target', 'debug', `patina-toy${EXE}`);
        const project = commandsWorkspace(path.join(run, 'project'), { front, toyProject, outside: OUTSIDE });
        frontEnd(front, env.PATINA_HOME, 'hosts', 'link', 'toy', linked);
        Object.assign(env, {
          PATINA_TEST_FRONT: front,
          PATINA_TEST_HOST: 'toy',
          PATINA_TEST_PROGRAM: linked,
          PATINA_TEST_UPDATE: path.join(OUTSIDE, 'update'),
          PATINA_TEST_NO_CHECKOUT_BIN: path.join(OUTSIDE, 'no-checkout', `patina-toy${EXE}`),
          PATINA_TEST_SIDE_FRONT: path.join(OUTSIDE, 'update', 'checkout', 'target', 'sidebin', `patina${EXE}`),
          PATINA_VSCODE_CARGO: path.join(OUTSIDE, 'update', WINDOWS ? 'cargo.cmd' : 'cargo'),
        });
        return project;
      },
    },
    {
      name: 'manifold-commands',
      suite: 'commands.test.js',
      needs: [...programNeeds, ...manifoldNeeds],
      required: false,
      setup(run, env) {
        const front = binFolder(path.join(run, 'bin'), { manifold: true });
        Object.assign(env, {
          PATINA_TEST_FRONT: front,
          PATINA_TEST_HOST: 'manifold',
          PATINA_TEST_PROGRAM: path.join(run, 'bin', `patina-manifold${SCRIPT}`),
        });
        return workspace(path.join(run, 'project'), { front, project: manifoldMod, script: script('component') });
      },
    },
    newProject('new-project', false),
    newProject('new-project-two', true),
  ];
}

/**
 * A workspace of one folder, `dir`, holding no project, with `patina.path` set to
 * `front`: the .code-workspace file to open. A workspace file, not the folder, so that
 * adding a folder to it doesn't restart the extension host the tests run in (a window
 * of one folder enters a new workspace to add one).
 */
function emptyWorkspace(dir, front) {
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(path.join(dir, 'folder'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'folder', 'README.md'), 'A folder for new Patina projects.\n');
  const file = path.join(dir, 'new.code-workspace');
  fs.writeFileSync(
    file,
    JSON.stringify({ folders: [{ path: 'folder' }], settings: { 'patina.path': front } }, null, 2) + '\n'
  );
  return file;
}

/**
 * Where the toy-commands configuration keeps its throwaway "patina-lang" and its
 * `patina-toy` in no checkout: outside this repository, so that no walk up from either
 * can reach patina-lang itself.
 */
const OUTSIDE = path.join(os.tmpdir(), 'patina-vscode-commands');

/** Run git with `args` in `cwd`, as a throwaway identity. */
function git(cwd, ...args) {
  cp.execFileSync('git', ['-c', 'user.name=Patina Test', '-c', 'user.email=test@example.invalid', ...args], {
    cwd,
    stdio: 'pipe',
  });
}

/**
 * The toy-commands workspace: `dir`, a copy of the counter with scripts/hello.pta; and
 * in `outside`: `update`, a throwaway "patina-lang" (`origin.git`, a bare
 * repository; `checkout`, a clone with a Cargo.toml and a copy of the toy's
 * `patina-toy` in target/debug; `other`, a second clone the tests push from) and a fake
 * cargo that logs its arguments to `cargo-calls.txt` and copies the toy's `patina-toy`
 * over the checkout's, as a build would (which fails while a server runs it on
 * Windows); `checkout/target/sidebin`, a front-end with a `patina-toy` beside it;
 * `no-checkout`, a copy of the toy's `patina-toy` in no checkout. `patina.path` is the
 * front-end. The folder to open.
 */
function commandsWorkspace(dir, { front, toyProject, outside }) {
  fs.rmSync(outside, { recursive: true, force: true });
  const update = path.join(outside, 'update');
  const seed = path.join(update, 'seed');
  fs.mkdirSync(seed, { recursive: true });
  fs.writeFileSync(path.join(seed, 'Cargo.toml'), '[workspace]\nmembers = []\n');
  // What makes it patina-lang to the extension: the toy's crate.
  fs.mkdirSync(path.join(seed, 'crates', 'patina-toy'), { recursive: true });
  fs.writeFileSync(path.join(seed, 'crates', 'patina-toy', 'Cargo.toml'), '[package]\nname = "patina-toy"\n');
  fs.writeFileSync(path.join(seed, '.gitignore'), '/target/\n');
  fs.writeFileSync(path.join(seed, 'README.md'), 'A throwaway patina-lang.\n');
  git(seed, 'init', '-q');
  git(seed, 'add', '.');
  git(seed, 'commit', '-q', '-m', 'seed');
  git(update, 'clone', '-q', '--bare', 'seed', 'origin.git');
  git(update, 'clone', '-q', 'origin.git', 'checkout');
  git(update, 'clone', '-q', 'origin.git', 'other');
  const built = path.join(update, 'checkout', 'target', 'debug');
  fs.mkdirSync(built, { recursive: true });
  fs.copyFileSync(TOY_BIN, path.join(built, `patina-toy${EXE}`));
  const calls = path.join(update, 'cargo-calls.txt');
  if (WINDOWS) {
    fs.writeFileSync(
      path.join(update, 'cargo.cmd'),
      [
        '@echo off',
        'echo fake cargo %*',
        `echo %*>> "${calls}"`,
        `copy /Y "${TOY_BIN}" "target\\debug\\patina-toy.exe" >nul || exit /b 1`,
        'echo     Finished `dev` profile (fake)',
        'exit /b 0',
        '',
      ].join('\r\n')
    );
  } else {
    const fake = path.join(update, 'cargo');
    fs.writeFileSync(
      fake,
      [
        '#!/bin/sh',
        'echo "fake cargo $*"',
        `echo "$*" >> '${calls}'`,
        `cp -f '${TOY_BIN}' target/debug/patina-toy || exit 1`,
        "echo '    Finished `dev` profile (fake)'",
        '',
      ].join('\n')
    );
    fs.chmodSync(fake, 0o755);
  }
  fs.mkdirSync(path.join(outside, 'no-checkout'), { recursive: true });
  fs.copyFileSync(TOY_BIN, path.join(outside, 'no-checkout', `patina-toy${EXE}`));
  // Another front-end with a toy beside it, inside the checkout but not its build: an
  // installed toy that "Update the toy patina" offers to replace with a link to the build.
  binFolder(path.join(update, 'checkout', 'target', 'sidebin'), { toy: true });
  return workspace(dir, { front, project: toyProject, script: script('actor') });
}

/** A program that is no front-end: it has no `which`, and says so on stderr, as a patina from before the front-end does. */
function fakeOldPatina(dir) {
  fs.mkdirSync(dir, { recursive: true });
  if (WINDOWS) {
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

/** A fresh copy of `config`'s project, with scripts/hello.pta and `patina.path` set to `front`: the folder to open. */
function workspace(dir, config) {
  copyProject(config.project, dir, config.script);
  fs.mkdirSync(path.join(dir, '.vscode'), { recursive: true });
  fs.writeFileSync(
    path.join(dir, '.vscode', 'settings.json'),
    JSON.stringify({ 'patina.path': config.front }, null, 2) + '\n'
  );
  return dir;
}

/**
 * A workspace of two folders, `mod` (a copy of the Manifold mod) and `toy` (a copy of
 * the counter), each with scripts/hello.pta, and a .pta file beside them in no
 * project; `patina.path` is the front-end, the only setting. The .code-workspace file
 * to open.
 */
function mixedWorkspace(dir, { front, toyProject, manifoldMod }) {
  fs.rmSync(dir, { recursive: true, force: true });
  copyProject(manifoldMod, path.join(dir, 'mod'), script('component'));
  copyProject(toyProject, path.join(dir, 'toy'), script('actor'));
  fs.writeFileSync(path.join(dir, 'scratch.pta'), script('actor'));
  const file = path.join(dir, 'mixed.code-workspace');
  fs.writeFileSync(
    file,
    JSON.stringify({ folders: [{ path: 'mod' }, { path: 'toy' }], settings: { 'patina.path': front } }, null, 2) + '\n'
  );
  return file;
}

/**
 * The PATH with every folder that holds a `patina` or a `patina-<id>` left out, so the
 * front-end finds only the programs a configuration puts beside it (and Manifold's
 * installed `patina` doesn't stand in for the front-end).
 */
function cleanPath() {
  const exts = WINDOWS ? ['', ...(process.env.PATHEXT || '.EXE;.CMD;.BAT').split(';')] : [''];
  const dropped = [];
  const kept = (process.env.PATH || '').split(path.delimiter).filter((dir) => {
    let names = [];
    try {
      names = fs.readdirSync(dir).map((n) => n.toLowerCase());
    } catch {
      return true;
    }
    const patina = names.some((n) =>
      exts.some((e) => n === `patina${e.toLowerCase()}` || (n.startsWith('patina-') && (e === '' || n.endsWith(e.toLowerCase()))))
    );
    if (patina) {
      dropped.push(dir);
    }
    return !patina;
  });
  for (const dir of dropped) {
    console.log(`(left out of PATH for the tests: ${dir}, which holds a patina program)`);
  }
  return kept.join(path.delimiter);
}

async function main() {
  const versions = process.argv.slice(2).length ? process.argv.slice(2) : [pinned(), 'stable'];
  // The Manifold release finds its own SDK; an engine checkout would override it.
  delete process.env.PATINA_MANIFOLD_ENGINE;
  // Nothing of a person's own patina, or of a patina this runs under.
  for (const name of ['PATINA_HOME', 'PATINA_DISPATCH', 'PATINA_PROGRAM']) {
    delete process.env[name];
  }
  process.env.PATH = cleanPath();
  const old = fakeOldPatina(path.join(CACHE, 'fake'));
  const configs = [];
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
  console.log(
    MANIFOLD_REAL ? `Manifold: the real patina-manifold ${MANIFOLD_REAL}` : `Manifold: the stand-in, running ${MANIFOLD_OLD}`
  );
  for (const version of versions) {
    const vscodeExecutablePath = await downloadAndUnzipVSCode({ version, cachePath: CACHE });
    for (const config of configs) {
      console.log(`\n== VS Code ${version}, ${config.name}: ${config.suite} ==`);
      const run = path.join(CACHE, `run-${version}-${config.name}`);
      const userData = path.join(run, 'user-data');
      const extensions = path.join(run, 'extensions');
      fs.rmSync(run, { recursive: true, force: true });
      // The configuration's own patina links and describe cache: never the person's.
      const home = path.join(run, 'patina-home');
      fs.mkdirSync(home, { recursive: true });
      const env = { PATINA_HOME: home };
      const open = config.setup(run, env);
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
          ...env,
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
