// Unit tests for projects.js: which host a file's project names, and which `patina
// --version` is Manifold's. Plain Node, no VS Code.
//
// Usage: node tests/projects.js

'use strict';

const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { hostOf, projectOf, isManifoldVersion, pathKey } = require('../projects');

const tests = [];
function test(name, body) {
  tests.push({ name, body });
}

/** A fresh folder holding `files` (path → text). */
function tree(files) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'patina-projects-'));
  for (const [file, text] of Object.entries(files)) {
    const full = path.join(dir, file);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, text);
  }
  return dir;
}

test("a patina.toml's host, in double or single quotes", () => {
  assert.strictEqual(hostOf('[package]\nname = "a"\nhost = "toy"\n'), 'toy');
  assert.strictEqual(hostOf("[package]\r\nhost = 'bevy'\r\n"), 'bevy');
  assert.strictEqual(hostOf('[package]\n  host="toy"  # the toy\n'), 'toy');
});

test('a host outside [package], or none, is no host', () => {
  assert.strictEqual(hostOf('[package]\nname = "a"\n'), undefined);
  assert.strictEqual(hostOf('host = "toy"\n[package]\nname = "a"\n'), undefined);
  assert.strictEqual(hostOf('[package]\nname = "a"\n[dependencies]\nhost = "x"\n'), undefined);
  assert.strictEqual(hostOf('[package]\nhost = ""\n'), undefined);
  assert.strictEqual(hostOf(''), undefined);
});

test('a mod.toml is Manifold; a patina.toml is its host, else the toy', () => {
  const dir = tree({
    'mod/mod.toml': '[package]\nid = "m"\n',
    'mod/scripts/a.pta': '',
    'toy/patina.toml': '[package]\nname = "t"\nhost = "toy"\n',
    'toy/scripts/deep/b.pta': '',
    'plain/patina.toml': '[package]\nname = "p"\n',
    'plain/scripts/c.pta': '',
    'bevy/patina.toml': "[package]\nhost = 'bevy'\n",
    'bevy/scripts/d.pta': '',
    'loose/e.pta': '',
  });
  try {
    assert.deepStrictEqual(projectOf(path.join(dir, 'mod/scripts/a.pta')), {
      root: path.join(dir, 'mod'),
      host: 'manifold',
    });
    assert.deepStrictEqual(projectOf(path.join(dir, 'toy/scripts/deep/b.pta')), {
      root: path.join(dir, 'toy'),
      host: 'toy',
    });
    assert.strictEqual(projectOf(path.join(dir, 'plain/scripts/c.pta')).host, 'toy');
    assert.strictEqual(projectOf(path.join(dir, 'bevy/scripts/d.pta')).host, 'bevy');
    // The temporary folder has no manifest above it.
    assert.strictEqual(projectOf(path.join(dir, 'loose/e.pta')), undefined);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('the nearer manifest wins, and mod.toml beside patina.toml is Manifold', () => {
  const dir = tree({
    'mod.toml': '[package]\nid = "outer"\n',
    'inner/patina.toml': '[package]\nhost = "toy"\n',
    'inner/scripts/a.pta': '',
    'scripts/b.pta': '',
    'both/mod.toml': '',
    'both/patina.toml': '[package]\nhost = "toy"\n',
    'both/scripts/c.pta': '',
  });
  try {
    assert.deepStrictEqual(projectOf(path.join(dir, 'inner/scripts/a.pta')), {
      root: path.join(dir, 'inner'),
      host: 'toy',
    });
    assert.deepStrictEqual(projectOf(path.join(dir, 'scripts/b.pta')), { root: dir, host: 'manifold' });
    assert.strictEqual(projectOf(path.join(dir, 'both/scripts/c.pta')).host, 'manifold');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("Manifold's --version names an SDK; the toy's doesn't", () => {
  assert.ok(isManifoldVersion('patina 0.1.0-preview.3 (c340ffe52a)\nSDK 0.2, contract 0.2.0, engine 629b098531\n'));
  assert.ok(isManifoldVersion('patina 0.2.0 for Manifold\n'));
  assert.ok(!isManifoldVersion('host toy (contract 0.1.0, `toy:host@0.1.0`)\n'));
  assert.ok(!isManifoldVersion('patina: the toy host has no command `--version`\n'));
  assert.ok(!isManifoldVersion(''));
});

test('two spellings of one path share a key where paths ignore case', () => {
  const a = path.resolve('Some', 'Dir');
  assert.strictEqual(pathKey(a), pathKey(path.join(a, 'x', '..')));
  if (process.platform === 'win32') {
    assert.strictEqual(pathKey(a.toUpperCase()), pathKey(a.toLowerCase()));
  }
});

let failures = 0;
for (const { name, body } of tests) {
  try {
    body();
    console.log(`ok - ${name}`);
  } catch (e) {
    failures++;
    console.log(`not ok - ${name}\n${e && e.stack ? e.stack : e}`);
  }
}
console.log(`${tests.length - failures} of ${tests.length} passed`);
process.exit(failures ? 1 : 0);
