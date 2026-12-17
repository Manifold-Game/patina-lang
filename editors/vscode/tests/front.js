// Unit tests for front.js: reading `patina which --json`'s answers (docs/hosts.md,
// section 6), a front-end that is missing or too old, the buttons each failure offers,
// what "once a session" is keyed on, finding the `patina.path` program, and where the
// front-end's links file is. Plain Node, no VS Code.
//
// Usage: node tests/front.js

'use strict';

const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const F = require('../front');

const tests = [];
function test(name, body) {
  tests.push({ name, body });
}

const program = path.join(os.tmpdir(), 'bin', process.platform === 'win32' ? 'patina.exe' : 'patina');

test("which's answer when it finds the host, as docs/hosts.md shows it", () => {
  const stdout =
    '{"host":"toy","program":"C:\\\\src\\\\patina-lang\\\\target\\\\debug\\\\patina-toy.exe","project":"C:\\\\learn\\\\garden","manifest":"C:\\\\learn\\\\garden\\\\patina.toml","found":"link"}\n';
  assert.deepStrictEqual(F.readWhich({ code: 0, stdout, stderr: '' }, { configured: 'patina', program }), {
    ok: true,
    host: 'toy',
    program: 'C:\\src\\patina-lang\\target\\debug\\patina-toy.exe',
    project: 'C:\\learn\\garden',
    manifest: 'C:\\learn\\garden\\patina.toml',
    found: 'link',
  });
  // With `--host`, no project: null is read as none.
  const hostOnly = F.readWhich(
    { code: 0, stdout: '{"found":"sibling","host":"toy","manifest":null,"program":"/b/patina-toy","project":null}\n' },
    { program }
  );
  assert.strictEqual(hostOnly.ok, true);
  assert.strictEqual(hostOnly.project, undefined);
  assert.strictEqual(hostOnly.found, 'sibling');
});

test("which's failure: its kind, message, hint and what it had worked out", () => {
  const stdout =
    '{"error":"this is a project for the \\"toy\\" host, and no patina-toy is installed","kind":"not-installed","hint":"install it with `cargo install --path crates/patina-toy` in a patina-lang checkout, or name a built one with `patina hosts link toy <path>`","host":"toy","project":"C:\\\\learn\\\\garden","manifest":"C:\\\\learn\\\\garden\\\\patina.toml","notes":[]}\n';
  const answer = F.readWhich({ code: 2, stdout, stderr: '' }, { program });
  assert.strictEqual(answer.ok, false);
  assert.strictEqual(answer.kind, 'not-installed');
  assert.strictEqual(answer.host, 'toy');
  assert.strictEqual(answer.project, 'C:\\learn\\garden');
  assert.strictEqual(answer.manifest, 'C:\\learn\\garden\\patina.toml');
  assert.match(answer.error, /no patina-toy is installed/);
  assert.match(answer.hint, /patina hosts link toy/);
  assert.deepStrictEqual(F.remedies(answer), ['link', 'setup']);
  assert.strictEqual(F.warningKey(answer), 'host:toy');
  assert.strictEqual(
    F.message(answer),
    'Patina: this is a project for the "toy" host, and no patina-toy is installed. Install it with `cargo install --path crates/patina-toy` in a patina-lang checkout, or name a built one with `patina hosts link toy <path>`.'
  );
  const none = F.readWhich(
    {
      code: 2,
      stdout:
        '{"error":"no patina project in C:\\\\x or any folder above it","hint":"looked for patina.toml, mod.toml","host":null,"kind":"no-project","manifest":null,"notes":[],"project":null}\n',
    },
    { program }
  );
  assert.strictEqual(none.kind, 'no-project');
  assert.strictEqual(none.host, undefined);
  assert.strictEqual(none.project, undefined);
  assert.strictEqual(F.warningKey(none), 'kind:no-project');
});

test("a patina.toml's own mistakes offer to open it, and are told once per manifest", () => {
  const answer = {
    ok: false,
    kind: 'no-host-named',
    error: 'C:\\g\\patina.toml names no host',
    hint: 'add `host = "<id>"` under `[package]`',
    host: undefined,
    project: 'C:\\g',
    manifest: 'C:\\g\\patina.toml',
  };
  assert.deepStrictEqual(F.remedies(answer), ['manifest', 'setup']);
  assert.match(F.warningKey(answer), /^kind:no-host-named:/);
  assert.notStrictEqual(F.warningKey(answer), F.warningKey({ ...answer, manifest: 'C:\\h\\patina.toml' }));
});

test('no program to run is no front-end: say how to install it', () => {
  const missing = F.readWhich({}, { configured: 'patina' });
  assert.strictEqual(missing.kind, F.NO_FRONT_END);
  assert.match(missing.error, /no `patina` command was found on the PATH/);
  assert.match(missing.hint, /cargo install --path crates\/patina-cli/);
  assert.deepStrictEqual(F.remedies(missing), ['install', 'settings']);
  assert.ok(F.isFrontEndFailure(missing));
  const named = F.readWhich({}, { configured: 'C:/nowhere/patina.exe' });
  assert.match(named.error, /no `C:\/nowhere\/patina.exe` command was found$/);
  assert.notStrictEqual(F.warningKey(missing), F.warningKey(named));
  const gone = new Error('spawn ENOENT');
  gone.code = 'ENOENT';
  assert.strictEqual(F.readWhich({ error: gone }, { configured: 'patina', program }).kind, F.NO_FRONT_END);
});

test('a patina that answers which with no JSON is from before the front-end', () => {
  // Manifold's preview.5 `patina` prints its usage, and the toy's old one names no command `which`.
  for (const stderr of [
    'usage: patina build|check|watch|publish <mod folder> [--engine <engine checkout>]\n       patina lsp\n',
    'patina: the toy host has no command `which`: it has check, build, run and interface\n',
  ]) {
    const answer = F.readWhich({ code: 2, stdout: '', stderr }, { configured: 'patina', program });
    assert.strictEqual(answer.kind, F.OLD_FRONT_END, stderr);
    assert.match(answer.error, /from before the front-end/);
    assert.ok(F.isFrontEndFailure(answer));
    assert.deepStrictEqual(F.remedies(answer), ['install', 'settings']);
    assert.ok(answer.said);
  }
  // A timeout is not "old".
  assert.strictEqual(F.readWhich({ error: new Error('it did not answer') }, { program }).kind, 'io');
});

test('the last JSON line wins over anything printed before it', () => {
  assert.deepStrictEqual(F.lastJson('warming up\n{"a":1}\n'), { a: 1 });
  assert.deepStrictEqual(F.lastJson('{"a":1}\n{"b":2}\r\n'), { b: 2 });
  assert.strictEqual(F.lastJson('[1,2]\nnot json\n{broken'), undefined);
  assert.strictEqual(F.lastJson(''), undefined);
});

test('how a host program was found, as a person reads it', () => {
  assert.strictEqual(F.foundText('link'), 'linked with `patina hosts link`');
  assert.strictEqual(F.foundText('sibling'), 'beside patina');
  assert.strictEqual(F.foundText('path'), 'on the PATH');
});

test('patina.path: a bare name on the PATH, a path from the workspace folder, ~ from home', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'patina-front-'));
  try {
    const exe = process.platform === 'win32' ? 'patina.exe' : 'patina';
    const bin = path.join(dir, 'bin');
    fs.mkdirSync(bin);
    fs.writeFileSync(path.join(bin, exe), '');
    fs.chmodSync(path.join(bin, exe), 0o755);
    const env = { PATH: bin, PATHEXT: '.EXE;.CMD' };
    assert.strictEqual(F.findProgram('patina', { env }), path.join(bin, exe));
    assert.strictEqual(F.findProgram('nothing-by-this-name', { env }), undefined);
    assert.strictEqual(F.findProgram('bin/patina', { folder: dir, env }), path.join(bin, exe));
    assert.strictEqual(F.findProgram('${workspaceFolder}/bin/patina', { folder: dir, env }), path.join(bin, exe));
    assert.strictEqual(F.findProgram(path.join(dir, 'missing', 'patina'), { env }), undefined);
    assert.strictEqual(F.expand('~/x', undefined, '/home/me'), path.join('/home/me', 'x'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("the links file's folder: PATINA_HOME, else the platform's configuration folder", () => {
  assert.strictEqual(F.configDir({ PATINA_HOME: '/tmp/ph', APPDATA: 'C:\\A' }, 'win32'), '/tmp/ph');
  assert.strictEqual(F.configDir({ APPDATA: 'C:\\Users\\me\\AppData\\Roaming' }, 'win32'), path.join('C:\\Users\\me\\AppData\\Roaming', 'patina'));
  assert.strictEqual(F.configDir({}, 'win32'), undefined);
  assert.strictEqual(F.configDir({ HOME: '/Users/me' }, 'darwin'), path.join('/Users/me', 'Library', 'Application Support', 'patina'));
  assert.strictEqual(F.configDir({ HOME: '/home/me', XDG_CONFIG_HOME: '/cfg' }, 'linux'), path.join('/cfg', 'patina'));
  assert.strictEqual(F.configDir({ HOME: '/home/me' }, 'linux'), path.join('/home/me', '.config', 'patina'));
});

test('two spellings of one path share a key where paths ignore case', () => {
  const a = path.resolve('Some', 'Dir');
  assert.strictEqual(F.pathKey(a), F.pathKey(path.join(a, 'x', '..')));
  assert.ok(F.samePath(a, path.join(a, '.')));
  assert.ok(!F.samePath(a, undefined));
  if (process.platform === 'win32') {
    assert.strictEqual(F.pathKey(a.toUpperCase()), F.pathKey(a.toLowerCase()));
  }
});

test('runs a real program and reads what it printed', async () => {
  const run = await F.runFront(process.execPath, ['-e', 'console.log(JSON.stringify({host:"toy",program:"p",project:"d",manifest:"m",found:"path"}))']);
  assert.strictEqual(run.code, 0);
  const answer = F.readWhich(run, { program: process.execPath });
  assert.strictEqual(answer.ok, true);
  assert.strictEqual(answer.found, 'path');
  const missing = await F.runFront(path.join(os.tmpdir(), 'no-such-patina-here'), ['which']);
  assert.strictEqual(F.readWhich(missing, { program: 'x', configured: 'x' }).kind, F.NO_FRONT_END);
});

(async () => {
  let failures = 0;
  for (const { name, body } of tests) {
    try {
      await body();
      console.log(`ok - ${name}`);
    } catch (e) {
      failures++;
      console.log(`not ok - ${name}\n${e && e.stack ? e.stack : e}`);
    }
  }
  console.log(`${tests.length - failures} of ${tests.length} passed`);
  process.exit(failures ? 1 : 0);
})();
