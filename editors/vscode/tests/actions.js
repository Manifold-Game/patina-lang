// Unit tests for actions.js: each action's command line on each host, where a toy
// `patina`'s checkout is, the installer's command line, the diagnostics' paths made
// absolute, and the context keys the menus' `when` clauses read. Plain Node, no VS Code.
//
// Usage: node tests/actions.js

'use strict';

const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const A = require('../actions');
const pkg = require('../package.json');

const tests = [];
function test(name, body) {
  tests.push({ name, body });
}

/** A fresh folder holding `files` (path → text; a path ending in `/` is a folder). */
function tree(files) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'patina-actions-'));
  for (const [file, text] of Object.entries(files)) {
    const full = path.join(dir, file);
    if (file.endsWith('/')) {
      fs.mkdirSync(full, { recursive: true });
    } else {
      fs.mkdirSync(path.dirname(full), { recursive: true });
      fs.writeFileSync(full, text);
    }
  }
  return dir;
}

test('each project action takes the folder; run takes --ticks when given', () => {
  const root = path.join('C:', 'src', 'my game');
  assert.deepStrictEqual(A.argsFor('check', root), ['check', root]);
  assert.deepStrictEqual(A.argsFor('build', root), ['build', root]);
  assert.deepStrictEqual(A.argsFor('watch', root), ['watch', root]);
  assert.deepStrictEqual(A.argsFor('fmt', root), ['fmt', root]);
  assert.deepStrictEqual(A.argsFor('run', root), ['run', root]);
  assert.deepStrictEqual(A.argsFor('run', root, 5), ['run', root, '--ticks', '5']);
  // --ticks is run's alone.
  assert.deepStrictEqual(A.argsFor('check', root, 5), ['check', root]);
  assert.throws(() => A.argsFor('lsp', root), /no Patina action/);
});

test('the toy has check, run and fmt; Manifold check, build, watch and fmt', () => {
  assert.deepStrictEqual(A.actionsFor('toy'), ['check', 'run', 'fmt']);
  assert.deepStrictEqual(A.actionsFor('manifold'), ['check', 'build', 'watch', 'fmt']);
  // Another host: what every host has.
  assert.deepStrictEqual(A.actionsFor('bevy'), ['check', 'fmt']);
  assert.ok(!A.hostHas('manifold', 'run'));
  assert.ok(!A.hostHas('toy', 'build'));
  assert.ok(!A.hostHas('toy', 'nonsense'));
  assert.match(A.whyNot('manifold', 'run'), /Manifold mods have no `patina run`/);
  assert.match(A.whyNot('toy', 'build'), /for Manifold mods/);
});

test("check, build and run are read by their host's problem matcher; watch and fmt are not", () => {
  for (const a of ['check', 'build', 'run']) {
    assert.deepStrictEqual(A.problemMatchersFor(a, 'toy'), ['$patina']);
    assert.deepStrictEqual(A.problemMatchersFor(a, 'manifold'), ['$patina-manifold']);
    // Another host, or one not known yet: both forms.
    assert.deepStrictEqual(A.problemMatchersFor(a, 'bevy'), ['$patina', '$patina-manifold']);
    assert.deepStrictEqual(A.problemMatchersFor(a, undefined), ['$patina', '$patina-manifold']);
  }
  for (const a of ['watch', 'fmt', 'update-toy', 'update-manifold']) {
    assert.deepStrictEqual(A.problemMatchersFor(a, 'toy'), []);
  }
});

test('a tick count is a whole number of at least one', () => {
  assert.strictEqual(A.parseTicks('5'), 5);
  assert.strictEqual(A.parseTicks(' 12 '), 12);
  for (const bad of ['', '0', '-1', '1.5', 'ten', undefined, '99999999999999999999']) {
    assert.strictEqual(A.parseTicks(bad), undefined, String(bad));
  }
});

test("the toy's checkout is the nearest folder above the binary with Cargo.toml and .git", () => {
  const dir = tree({
    'patina-lang/Cargo.toml': '[workspace]\n',
    'patina-lang/.git/': '',
    'patina-lang/crates/patina-toy/Cargo.toml': '[package]\n',
    'patina-lang/target/debug/patina-toy.exe': '',
    // A worktree: its .git is a file.
    'worktree/Cargo.toml': '',
    'worktree/.git': 'gitdir: elsewhere\n',
    'worktree/target/debug/patina-toy': '',
    // A Cargo.toml with no .git above it, and a .git with no Cargo.toml.
    'loose/Cargo.toml': '',
    'loose/target/debug/patina-toy': '',
    'repo-only/.git/': '',
    'repo-only/bin/patina-toy': '',
  });
  try {
    assert.strictEqual(A.findCheckout(path.join(dir, 'patina-lang/target/debug/patina-toy.exe')), path.join(dir, 'patina-lang'));
    assert.strictEqual(A.findCheckout(path.join(dir, 'worktree/target/debug/patina-toy')), path.join(dir, 'worktree'));
    // The temporary folder has neither above it.
    assert.strictEqual(A.findCheckout(path.join(dir, 'loose/target/debug/patina-toy')), undefined);
    assert.strictEqual(A.findCheckout(path.join(dir, 'repo-only/bin/patina-toy')), undefined);
    // A binary that isn't there yet: walked up from as named.
    assert.strictEqual(A.findCheckout(path.join(dir, 'patina-lang/target/release/patina-toy')), path.join(dir, 'patina-lang'));
    // patina-lang has the toy's crate; another Rust repository doesn't, and isn't updated.
    assert.ok(A.isPatinaLang(path.join(dir, 'patina-lang')));
    assert.ok(!A.isPatinaLang(path.join(dir, 'worktree')));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('updating the toy pulls fast-forward only, then builds the toy patina', () => {
  assert.deepStrictEqual(A.updateToySteps(), [
    { command: 'git', args: ['pull', '--ff-only'] },
    { command: 'cargo', args: ['build', '-p', 'patina-toy', '--bin', 'patina-toy'] },
  ]);
  assert.strictEqual(A.updateToySteps({ cargo: '/tmp/fake-cargo' })[1].command, '/tmp/fake-cargo');
});

test("the toy's build in its checkout, and when to offer to link it", () => {
  const checkout = path.join('C:', 'src', 'patina-lang');
  assert.strictEqual(A.builtToy(checkout, 'win32'), path.join(checkout, 'target', 'debug', 'patina-toy.exe'));
  assert.strictEqual(A.builtToy(checkout, 'linux'), path.join(checkout, 'target', 'debug', 'patina-toy'));
  const built = A.builtToy(checkout, 'win32');
  const there = () => true;
  const missing = () => false;
  const onPath = { found: 'path', program: path.join('C:', 'cargo', 'bin', 'patina-toy.exe') };
  assert.ok(A.offersLink(onPath, built, there), 'found on the PATH, and the build is elsewhere');
  assert.ok(!A.offersLink(onPath, built, missing), 'no build to link');
  assert.ok(!A.offersLink({ found: 'link', program: onPath.program }, built, there), 'already linked');
  assert.ok(!A.offersLink({ found: 'sibling', program: built }, built, there), 'already the build');
  assert.ok(!A.offersLink(undefined, built, there));
});

test("Manifold's installer: PowerShell on Windows, curl and sh elsewhere", () => {
  assert.deepStrictEqual(A.installerCommand('win32'), {
    command: 'powershell',
    args: [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-Command',
      'irm https://docs.manifold.quest/patina/install.ps1 | iex',
    ],
  });
  for (const platform of ['linux', 'darwin']) {
    assert.deepStrictEqual(A.installerCommand(platform), {
      command: '/bin/sh',
      args: ['-c', 'curl -fsSL https://docs.manifold.quest/patina/install.sh | sh'],
    });
  }
});

test("a diagnostic's path is completed from the project's folder, in both forms", () => {
  const root = 'C:\\games\\counter';
  assert.strictEqual(
    A.absolutize('scripts/bad.pta:3:9 P0208 there is no function `prnt`', root),
    'C:/games/counter/scripts/bad.pta:3:9 P0208 there is no function `prnt`'
  );
  assert.strictEqual(A.absolutize('  --> scripts/hello.pta:11:9', root), '  --> C:/games/counter/scripts/hello.pta:11:9');
  // Already absolute: as it was.
  assert.strictEqual(A.absolutize('D:/x/a.pta:1:2 P0101 no', root), 'D:/x/a.pta:1:2 P0101 no');
  assert.strictEqual(A.absolutize('/home/a/b.pta:1:2 P0101 no', '/home/a'), '/home/a/b.pta:1:2 P0101 no');
  assert.strictEqual(A.absolutize('  --> scripts/a.pta:1:2', '/home/me/mod/'), '  --> /home/me/mod/scripts/a.pta:1:2');
  // Everything else is left alone.
  for (const line of [
    'counter: 1 script checked',
    '  help: did you mean `print`?',
    'error[P0208]: there is no function `prnt`',
    'tick 1: count 1',
    '3 |         prnt("x")',
  ]) {
    assert.strictEqual(A.absolutize(line, root), line);
  }
});

test('the problem patterns read both forms, and the absolute paths', () => {
  const [toy, manifold] = pkg.contributes.problemPatterns;
  const toyRe = new RegExp(toy.regexp);
  const m = toyRe.exec('C:/games/counter/scripts/bad.pta:3:9 P0208 there is no function `prnt`');
  assert.ok(m);
  assert.strictEqual(m[toy.file], 'C:/games/counter/scripts/bad.pta');
  assert.strictEqual(m[toy.line], '3');
  assert.strictEqual(m[toy.column], '9');
  assert.strictEqual(m[toy.code], 'P0208');
  assert.strictEqual(m[toy.message], 'there is no function `prnt`');
  assert.ok(!toyRe.test('  --> C:/x/a.pta:3:9'), "Manifold's location line isn't the toy's form");
  assert.ok(!toyRe.test('counter: 1 script checked'));
  const [first, second] = manifold.patterns.map((p) => ({ ...p, re: new RegExp(p.regexp) }));
  const e = first.re.exec('error[P0208]: there is no function `prnt`');
  assert.strictEqual(e[first.severity], 'error');
  assert.strictEqual(e[first.code], 'P0208');
  assert.strictEqual(e[first.message], 'there is no function `prnt`');
  assert.strictEqual(first.re.exec('warning[P0972]: every copy of `Hello` loses `count`')[first.severity], 'warning');
  const l = second.re.exec('  --> C:/games/mod/scripts/hello.pta:11:9');
  assert.strictEqual(l[second.file], 'C:/games/mod/scripts/hello.pta');
  assert.strictEqual(l[second.line], '11');
  assert.strictEqual(l[second.column], '9');
  for (const matcher of pkg.contributes.problemMatchers) {
    assert.strictEqual(matcher.owner, 'patina-task', "not the language server's owner");
    assert.strictEqual(matcher.source, 'patina task', "not the language server's source");
  }
});

test('the context keys: the active host, and which projects have each action', () => {
  const projects = [
    { root: 'c:\\w\\mod', host: 'manifold' },
    { root: 'C:\\w\\toy', host: 'toy' },
  ];
  const toy = A.contextKeys(projects, 'toy');
  assert.strictEqual(toy['patina.activeHost'], 'toy');
  assert.strictEqual(toy['patina.activeHas.run'], true);
  assert.strictEqual(toy['patina.activeHas.build'], false);
  assert.strictEqual(toy['patina.activeHas.check'], true);
  assert.strictEqual(toy['patina.has.run'], true);
  assert.strictEqual(toy['patina.has.build'], true);
  assert.strictEqual(toy['patina.hasToy'], true);
  assert.strictEqual(toy['patina.hasManifold'], true);
  // Each folder in both drive-letter spellings, as `resourcePath` may give it.
  assert.deepStrictEqual(Object.keys(toy['patina.folders.run']).sort(), ['C:\\w\\toy', 'c:\\w\\toy']);
  assert.deepStrictEqual(Object.keys(toy['patina.folders.build']).sort(), ['C:\\w\\mod', 'c:\\w\\mod']);
  assert.strictEqual(Object.keys(toy['patina.folders.check']).length, 4);

  const mod = A.contextKeys(projects, 'manifold');
  assert.strictEqual(mod['patina.activeHas.run'], false);
  assert.strictEqual(mod['patina.activeHas.build'], true);
  assert.strictEqual(mod['patina.activeHas.watch'], true);

  const none = A.contextKeys([{ root: '/w/mod', host: 'manifold' }], undefined);
  assert.strictEqual(none['patina.activeHost'], '');
  assert.strictEqual(none['patina.activeHas.check'], false);
  assert.strictEqual(none['patina.has.run'], false);
  assert.deepStrictEqual(none['patina.folders.check'], { '/w/mod': true });
});

/**
 * A `when` clause of the menus, evaluated against `keys` and a resource: enough of VS
 * Code's grammar for the clauses package.json uses (`&&`, `||`, `!`, `==`, `in`).
 */
function evaluate(clause, keys) {
  return clause.split('||').some((alt) =>
    alt.split('&&').every((raw) => {
      let term = raw.trim();
      let not = false;
      if (term.startsWith('!')) {
        not = true;
        term = term.slice(1).trim();
      }
      let value;
      let m;
      if ((m = /^(\S+)\s*==\s*(\S+)$/.exec(term))) {
        value = String(keys[m[1]] ?? '') === m[2];
      } else if ((m = /^(\S+)\s+in\s+(\S+)$/.exec(term))) {
        const set = keys[m[2]] || {};
        value = Object.prototype.hasOwnProperty.call(set, keys[m[1]]);
      } else {
        value = !!keys[term];
      }
      return not ? !value : value;
    })
  );
}

function menu(where, command) {
  return pkg.contributes.menus[where].filter((m) => m.command === command);
}

test("the editor's title shows check and run for a toy file, check and build for a mod's", () => {
  const projects = [
    { root: 'c:\\w\\mod', host: 'manifold' },
    { root: 'c:\\w\\toy', host: 'toy' },
  ];
  const buttons = (host) =>
    pkg.contributes.menus['editor/title']
      .filter((m) => m.group.startsWith('navigation'))
      .filter((m) => evaluate(m.when, { ...A.contextKeys(projects, host), resourceLangId: 'patina' }))
      .map((m) => m.command);
  assert.deepStrictEqual(buttons('toy'), ['patina.check', 'patina.run']);
  assert.deepStrictEqual(buttons('manifold'), ['patina.check', 'patina.build']);
  // A file in no project, and another language's file, get none.
  assert.deepStrictEqual(buttons(undefined), []);
  const other = pkg.contributes.menus['editor/title'].filter((m) =>
    evaluate(m.when, { ...A.contextKeys(projects, 'toy'), resourceLangId: 'rust' })
  );
  assert.deepStrictEqual(other, []);
  const icons = Object.fromEntries(pkg.contributes.commands.map((c) => [c.command, c.icon]));
  assert.strictEqual(icons['patina.check'], '$(check)');
  assert.strictEqual(icons['patina.run'], '$(play)');
  assert.strictEqual(icons['patina.build'], '$(package)');
});

test("the … menu and the palette offer run only for the toy, build and watch only for a mod", () => {
  const projects = [
    { root: 'c:\\w\\mod', host: 'manifold' },
    { root: 'c:\\w\\toy', host: 'toy' },
  ];
  const shown = (where, command, host, extra = {}) =>
    menu(where, command).some((m) =>
      evaluate(m.when, { ...A.contextKeys(projects, host), resourceLangId: 'patina', ...extra })
    );
  for (const where of ['editor/title', 'commandPalette']) {
    assert.ok(shown(where, 'patina.runTicks', 'toy'), where);
    assert.ok(!shown(where, 'patina.runTicks', 'manifold'), where);
    assert.ok(shown(where, 'patina.watch', 'manifold'), where);
    assert.ok(!shown(where, 'patina.watch', 'toy'), where);
    assert.ok(shown(where, 'patina.fmt', 'toy') && shown(where, 'patina.fmt', 'manifold'), where);
  }
  assert.ok(!shown('commandPalette', 'patina.run', 'manifold'));
  assert.ok(shown('commandPalette', 'patina.run', 'toy'));
  // With no Patina file active, the palette offers what some project has.
  assert.ok(shown('commandPalette', 'patina.run', undefined));
  assert.ok(shown('commandPalette', 'patina.build', undefined));
  assert.ok(!menu('commandPalette', 'patina.run').some((m) => evaluate(m.when, A.contextKeys([projects[0]], undefined))));
});

test("the explorer offers each project folder its host's actions, and .pta files what some project has", () => {
  const projects = [
    { root: 'c:\\w\\mod', host: 'manifold' },
    { root: 'c:\\w\\toy', host: 'toy' },
  ];
  const keys = A.contextKeys(projects, undefined);
  const commandsFor = (extra) =>
    pkg.contributes.menus['explorer/context']
      .filter((m) => evaluate(m.when, { ...keys, ...extra }))
      .map((m) => m.command);
  assert.deepStrictEqual(commandsFor({ explorerResourceIsFolder: true, resourcePath: 'c:\\w\\toy' }), [
    'patina.check',
    'patina.run',
    'patina.runTicks',
    'patina.fmt',
  ]);
  assert.deepStrictEqual(commandsFor({ explorerResourceIsFolder: true, resourcePath: 'c:\\w\\mod' }), [
    'patina.check',
    'patina.build',
    'patina.watch',
    'patina.fmt',
  ]);
  assert.deepStrictEqual(commandsFor({ explorerResourceIsFolder: true, resourcePath: 'c:\\w\\mod\\scripts' }), []);
  assert.strictEqual(commandsFor({ resourceExtname: '.pta', resourcePath: 'c:\\w\\toy\\scripts\\a.pta' }).length, 6);
  assert.deepStrictEqual(commandsFor({ resourceExtname: '.rs', resourcePath: 'c:\\w\\toy\\a.rs' }), []);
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
