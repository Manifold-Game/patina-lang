// The extension in a real VS Code, in a workspace of two folders: `mod`, a Manifold
// mod, and `toy`, a toy project, with a .pta file beside them in no project.
// `patina.path` names the front-end, the only setting; `patina-manifold` is beside it.
// tests/integration/run.js makes the workspace.
//
// With `patina-toy` beside it too (PATINA_TEST_TOY_INSTALLED): each file is served by
// its own host's server, `patina --host <id> lsp`, and by no other; two clients run,
// each started when its first file opens; hover answers in both; the status bar names
// the host; a file in no project goes to neither; linking another toy build in a
// terminal while VS Code is open (`patina hosts link toy`) restarts the toy's client
// alone, and the restart command restarts both.
//
// Without it: the toy's files go to no server (Manifold's is never sent one), one
// warning carries the front-end's message, that no patina-toy is installed, with "Link
// a build…" and "Open editor setup", once a session; choosing "Link a build…" and a
// built `patina-toy` links it and starts the toy's server, leaving Manifold's.
//
// Each script has one mistake (`prnt`, P0208, in both hosts) and declares its unit
// with its own host's word (`actor` for the toy, `component` for Manifold): the
// other host's server would refuse that word (P0101), or check nothing, so a file
// whose diagnostics are exactly P0208 was checked by its own host.

'use strict';

const assert = require('assert');
const cp = require('child_process');
const path = require('path');
const vscode = require('vscode');

const FRONT = process.env.PATINA_TEST_FRONT;
const INSTALLED = !!process.env.PATINA_TEST_TOY_INSTALLED;
/** The toy's program beside the front-end (when installed), and a second build of it elsewhere. */
const TOY_PROGRAM = process.env.PATINA_TEST_TOY_PROGRAM;
const TOY_BUILD = process.env.PATINA_TEST_TOY_BUILD;
const MANIFOLD_PROGRAM = process.env.PATINA_TEST_MANIFOLD_PROGRAM;
const LINK = 'Link a build…';

const errors = [];
vscode.window.showErrorMessage = (message) => {
  errors.push(String(message));
  return Promise.resolve(undefined);
};
/** Each warning (its message and buttons), and what the next answers: a promise the test settles. */
const warnings = [];
let answerWarning;
const warningAnswered = new Promise((resolve) => {
  answerWarning = resolve;
});
vscode.window.showWarningMessage = (message, ...items) => {
  warnings.push({ message: String(message), items });
  return warningAnswered;
};
const infos = [];
vscode.window.showInformationMessage = (message) => {
  infos.push(String(message));
  return Promise.resolve(undefined);
};
/** The file the next open dialog picks. */
let picked;
vscode.window.showOpenDialog = async () => (picked ? [vscode.Uri.file(picked)] : undefined);

async function waitFor(what, check, ms = 60 * 1000) {
  const end = Date.now() + ms;
  for (;;) {
    const got = await check();
    if (got) {
      return got;
    }
    if (Date.now() > end) {
      throw new Error(
        `timed out waiting for ${what}; errors shown: ${JSON.stringify(errors)}; warnings: ${JSON.stringify(warnings)}`
      );
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function codes(doc) {
  return vscode.languages
    .getDiagnostics(doc.uri)
    .map((d) => (typeof d.code === 'object' ? d.code.value : d.code))
    .sort();
}

/** Waits for P0208 on `doc`, then, once its server has had a moment more, that P0208 is all it has. */
async function onlyP0208(doc) {
  await waitFor(`P0208 in ${doc.uri.fsPath}`, () => codes(doc).includes('P0208'));
  await sleep(1500);
  assert.deepStrictEqual(codes(doc), ['P0208'], `the diagnostics of ${doc.uri.fsPath}`);
}

function same(a, b) {
  return path.resolve(a).toLowerCase() === path.resolve(b).toLowerCase();
}

function folder(name) {
  const f = vscode.workspace.workspaceFolders.find((w) => w.name === name);
  assert.ok(f, `a workspace folder ${name}`);
  return f.uri.fsPath;
}

async function open(file) {
  const doc = await vscode.workspace.openTextDocument(file);
  await vscode.window.showTextDocument(doc);
  return doc;
}

async function hoverText(doc, word) {
  const at = doc.positionAt(doc.getText().indexOf(word)).translate(0, 1);
  const hovers = await vscode.commands.executeCommand('vscode.executeHoverProvider', doc.uri, at);
  return (hovers || [])
    .flatMap((h) => h.contents)
    .map((c) => (typeof c === 'string' ? c : c.value))
    .join('\n');
}

/** Run the front-end as a person would in a terminal: `patina <args>`, with this configuration's PATINA_HOME. */
function patina(...args) {
  return cp.execFileSync(FRONT, args, { encoding: 'utf8', stdio: 'pipe' });
}

describe(`Patina in a workspace of a mod and a toy project (patina-toy ${INSTALLED ? 'installed' : 'not installed'})`, function () {
  let api;
  let mod;
  let toy;

  /** The running server of `host`. */
  function serverOf(host) {
    return api.servers.find((s) => s.host === host);
  }

  before(async function () {
    assert.ok(FRONT && TOY_BUILD && MANIFOLD_PROGRAM, 'run tests/integration/run.js');
    mod = await open(path.join(folder('mod'), 'scripts', 'hello.pta'));
    const ext = vscode.extensions.getExtension('manifoldgames.patina');
    api = await ext.activate();
    await waitFor("Manifold's server", async () => {
      await api.settled();
      return api.servers.length > 0 && api.servers.every((s) => s.client.isRunning());
    });
  });

  it("starts Manifold's server alone for the mod's file, for the mod's folder alone", async function () {
    const servers = api.servers;
    assert.strictEqual(servers.length, 1, JSON.stringify(servers.map((s) => s.host)));
    assert.strictEqual(servers[0].host, 'manifold');
    assert.ok(same(servers[0].command, FRONT));
    assert.deepStrictEqual(servers[0].args, ['--host', 'manifold', 'lsp']);
    assert.ok(same(servers[0].program, MANIFOLD_PROGRAM), servers[0].program);
    assert.ok(!servers[0].catchAll, 'its selector names its folders');
    assert.deepStrictEqual(servers[0].roots.map((r) => path.basename(r)), ['mod']);
    assert.strictEqual(api.status.text, 'Patina: manifold');
    await onlyP0208(mod);
  });

  it('asks the front-end, and only it, which host each project is', async function () {
    const toyAnswer = await api.which(folder('toy'));
    const modAnswer = await api.which(folder('mod'));
    assert.strictEqual(modAnswer.ok, true);
    assert.strictEqual(modAnswer.host, 'manifold');
    assert.strictEqual(modAnswer.found, 'sibling');
    if (INSTALLED) {
      assert.strictEqual(toyAnswer.ok, true);
      assert.ok(same(toyAnswer.program, TOY_PROGRAM));
    } else {
      assert.strictEqual(toyAnswer.ok, false);
      assert.strictEqual(toyAnswer.kind, 'not-installed');
      assert.strictEqual(toyAnswer.host, 'toy');
    }
    // No `patina.hosts`: the one setting is the front-end.
    const settings = vscode.extensions.getExtension('manifoldgames.patina').packageJSON.contributes.configuration.properties;
    assert.deepStrictEqual(Object.keys(settings).sort(), ['patina.path', 'patina.server.extraArgs', 'patina.trace.server']);
  });

  if (INSTALLED) {
    it("starts the toy's server when a toy file opens, and each file goes to its own", async function () {
      toy = await open(path.join(folder('toy'), 'scripts', 'hello.pta'));
      await waitFor('two servers', async () => {
        await api.settled();
        return api.servers.length === 2 && api.servers.every((s) => s.client.isRunning());
      });
      const manifold = serverOf('manifold');
      const toyServer = serverOf('toy');
      assert.ok(manifold && toyServer, JSON.stringify(api.servers.map((s) => s.host)));
      assert.deepStrictEqual(toyServer.args, ['--host', 'toy', 'lsp']);
      assert.ok(same(toyServer.program, TOY_PROGRAM));
      assert.deepStrictEqual(toyServer.roots.map((r) => path.basename(r)), ['toy']);
      assert.strictEqual(api.route(toy.uri).host, 'toy');
      assert.strictEqual(api.route(mod.uri).host, 'manifold');
      await onlyP0208(toy);
      await onlyP0208(mod);
      // Each server was sent its own host's files, and none of the other's.
      const toyUri = toy.uri.toString();
      const modUri = mod.uri.toString();
      assert.ok(serverOf('toy').sent.includes(toyUri), 'the toy file went to the toy server');
      assert.ok(!serverOf('toy').sent.includes(modUri), 'the mod file did not go to the toy server');
      assert.ok(serverOf('manifold').sent.includes(modUri), "the mod file went to Manifold's server");
      assert.ok(!serverOf('manifold').sent.includes(toyUri), "the toy file did not go to Manifold's server");
      assert.strictEqual(api.status.text, 'Patina: toy');
      assert.match(api.status.tooltip, /^Program: .*patina-toy.* \(beside patina\)$/m);
      assert.deepStrictEqual(errors, []);
      assert.deepStrictEqual(warnings, []);
    });

    it('answers hover in both', async function () {
      assert.match(await waitFor('a hover in the toy file', () => hoverText(toy, 'count')), /count/);
      assert.match(await waitFor('a hover in the mod file', () => hoverText(mod, 'count')), /count/);
    });

    it('names the host of the active file in the status bar', async function () {
      await vscode.window.showTextDocument(mod);
      await waitFor('Patina: manifold', () => api.status.text === 'Patina: manifold');
      await vscode.window.showTextDocument(toy);
      await waitFor('Patina: toy', () => api.status.text === 'Patina: toy');
    });

    it('sends a file in no project to neither server, and restarts neither', async function () {
      const clients = api.servers.map((s) => s.client);
      const scratch = await open(path.join(path.dirname(folder('toy')), 'scratch.pta'));
      await sleep(500);
      await api.settled();
      assert.ok(api.route(scratch.uri).loose, JSON.stringify(api.route(scratch.uri)));
      assert.deepStrictEqual(
        api.servers.map((s) => s.client),
        clients,
        'the same two clients'
      );
      for (const s of api.servers) {
        assert.ok(!s.sent.includes(scratch.uri.toString()), `not sent to ${s.host}`);
      }
      assert.match(api.status.text, /Patina: no project/);
      await vscode.commands.executeCommand('workbench.action.closeActiveEditor');
      await vscode.window.showTextDocument(toy);
    });

    it("restarts the toy's client alone when a terminal links another toy build", async function () {
      const manifoldClient = serverOf('manifold').client;
      const toyClient = serverOf('toy').client;
      patina('hosts', 'link', 'toy', TOY_BUILD);
      await waitFor('the linked build serving the toy', async () => {
        await api.settled();
        const s = serverOf('toy');
        return s && same(s.program, TOY_BUILD) && s.client.isRunning();
      });
      assert.strictEqual(toyClient.isRunning(), false, 'the old toy client stopped');
      assert.strictEqual(serverOf('toy').found, 'link');
      assert.strictEqual(serverOf('manifold').client, manifoldClient, "Manifold's client is the same one");
      assert.ok(manifoldClient.isRunning());
      assert.strictEqual(api.servers.length, 2);
      await onlyP0208(toy);
      await vscode.window.showTextDocument(toy);
      await waitFor('the tooltip naming the link', () => /\(linked with `patina hosts link`\)/.test(api.status.tooltip));
      patina('hosts', 'unlink', 'toy');
      await waitFor('the sibling serving the toy again', async () => {
        await api.settled();
        const s = serverOf('toy');
        return s && same(s.program, TOY_PROGRAM) && s.client.isRunning();
      });
      assert.strictEqual(serverOf('manifold').client, manifoldClient);
    });

    it('restarts both with "Patina: Restart language server"', async function () {
      const before = api.servers.map((s) => s.client);
      await vscode.commands.executeCommand('patina.restartServer');
      await api.settled();
      const after = api.servers;
      assert.strictEqual(after.length, 2);
      for (const s of after) {
        assert.ok(s.client.isRunning());
        assert.ok(!before.includes(s.client), `a new client for ${s.host}`);
      }
      await onlyP0208(toy);
      await onlyP0208(mod);
      assert.deepStrictEqual(errors, []);
      assert.deepStrictEqual(warnings, []);
    });
  } else {
    it("sends a toy file to no server, and says once that no patina-toy is installed, offering to link one", async function () {
      toy = await open(path.join(folder('toy'), 'scripts', 'hello.pta'));
      await waitFor('the warning', () => warnings.length > 0);
      await api.settled();
      assert.strictEqual(warnings.length, 1, JSON.stringify(warnings));
      assert.match(warnings[0].message, /this is a project for the "toy" host, and no patina-toy is installed/);
      assert.match(warnings[0].message, /patina hosts link toy/);
      assert.deepStrictEqual(warnings[0].items, [LINK, 'Open editor setup']);
      assert.strictEqual(api.route(toy.uri).failure, 'not-installed');
      assert.strictEqual(api.route(toy.uri).command, undefined);
      assert.strictEqual(api.servers.length, 1, 'only Manifold runs');
      const manifold = serverOf('manifold');
      assert.ok(!manifold.sent.includes(toy.uri.toString()), "the toy file was not sent to Manifold's server");
      assert.ok(!manifold.roots.some((r) => path.basename(r) === 'toy'));
      assert.ok(!manifold.catchAll);
      assert.match(api.status.text, /Patina: toy/);
      assert.match(api.status.text, /warning/);
      assert.match(api.status.tooltip, /No server: this is a project for the "toy" host/);
      await sleep(2000);
      assert.deepStrictEqual(codes(toy), [], 'no server checked the toy file');
      assert.deepStrictEqual(errors, []);
    });

    it('says it once a session, however many toy files open and restarts run', async function () {
      await open(path.join(folder('toy'), 'scripts', 'counter.pta'));
      await vscode.commands.executeCommand('patina.restartServer');
      await api.settled();
      await sleep(500);
      assert.strictEqual(warnings.length, 1, JSON.stringify(warnings));
      const manifold = serverOf('manifold');
      assert.ok(manifold.client.isRunning());
      assert.ok(!manifold.sent.some((u) => u.includes('/toy/')), JSON.stringify(manifold.sent));
      await onlyP0208(mod);
    });

    it("links the build picked from \"Link a build…\" and starts the toy's server, leaving Manifold's", async function () {
      const manifoldClient = serverOf('manifold').client;
      picked = TOY_BUILD;
      answerWarning(LINK);
      await waitFor('the toy server', async () => {
        await api.settled();
        const s = serverOf('toy');
        return s && s.client.isRunning();
      });
      assert.ok(same(serverOf('toy').program, TOY_BUILD));
      assert.strictEqual(serverOf('toy').found, 'link');
      assert.match(patina('hosts'), /toy\s+link\s/, 'the front-end has the link');
      assert.ok(infos.some((m) => /linked host toy/.test(m)), JSON.stringify(infos));
      await vscode.window.showTextDocument(toy);
      await onlyP0208(toy);
      assert.strictEqual(serverOf('manifold').client, manifoldClient, "Manifold's client is the same one");
      assert.ok(manifoldClient.isRunning());
      assert.strictEqual(warnings.length, 1);
      assert.deepStrictEqual(errors, []);
    });
  }
});
