// The extension in a real VS Code, in a workspace of two folders: `mod`, a Manifold
// mod, and `toy`, a toy project, with `patina.path` set to Manifold's `patina`.
// tests/integration/run.js makes the workspace.
//
// With `patina.hosts.toy` set to the toy's `patina` (PATINA_TEST_HOSTS_SET): each
// file is served by its own host's server, and by no other; two clients run, each
// started when its first file opens; hover answers in both; the status bar names the
// host; a file in no project goes to neither; changing `patina.hosts` restarts the
// toy's client alone, and the restart command both.
//
// Without it: the toy's files go to no server (Manifold's is never sent one), one
// notification says to set `patina.hosts.toy`, once a session, and setting it starts
// the toy's server.
//
// Each script has one mistake (`prnt`, P0208, in both hosts) and declares its unit
// with its own host's word (`actor` for the toy, `component` for Manifold): the
// other host's server would refuse that word (P0101), or check nothing, so a file
// whose diagnostics are exactly P0208 was checked by its own host.

'use strict';

const assert = require('assert');
const path = require('path');
const vscode = require('vscode');

const TOY_BIN = process.env.PATINA_TEST_BIN;
const MANIFOLD_BIN = process.env.PATINA_TEST_MANIFOLD_BIN;
const HOSTS_SET = !!process.env.PATINA_TEST_HOSTS_SET;

const errors = [];
vscode.window.showErrorMessage = (message) => {
  errors.push(String(message));
  return Promise.resolve(undefined);
};
const warnings = [];
vscode.window.showWarningMessage = (message) => {
  warnings.push(String(message));
  return Promise.resolve(undefined);
};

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

async function setHosts(value) {
  await vscode.workspace
    .getConfiguration('patina')
    .update('hosts', value, vscode.ConfigurationTarget.Workspace);
}

describe(`Patina in a workspace of a mod and a toy project (patina.hosts.toy ${HOSTS_SET ? 'set' : 'unset'})`, function () {
  let api;
  let mod;
  let toy;

  /** The running server whose command is `bin`. */
  function serverOf(bin) {
    return api.servers.find((s) => same(s.command, bin));
  }

  before(async function () {
    assert.ok(TOY_BIN && MANIFOLD_BIN, 'run tests/integration/run.js');
    mod = await open(path.join(folder('mod'), 'scripts', 'hello.pta'));
    const ext = vscode.extensions.getExtension('manifoldgames.patina');
    api = await ext.activate();
    await api.settled();
  });

  it("starts Manifold's server alone for the mod's file, for the mod's folder alone", async function () {
    const servers = api.servers;
    assert.strictEqual(servers.length, 1, JSON.stringify(servers.map((s) => s.command)));
    assert.ok(same(servers[0].command, MANIFOLD_BIN));
    assert.ok(!servers[0].catchAll, 'its selector names its folders');
    assert.deepStrictEqual(servers[0].roots.map((r) => path.basename(r)), ['mod']);
    assert.strictEqual(api.status.text, 'Patina: manifold');
    await onlyP0208(mod);
  });

  if (HOSTS_SET) {
    it("starts the toy's server when a toy file opens, and each file goes to its own", async function () {
      toy = await open(path.join(folder('toy'), 'scripts', 'hello.pta'));
      await waitFor('two servers', async () => {
        await api.settled();
        return api.servers.length === 2 && api.servers.every((s) => s.client.isRunning());
      });
      const manifold = serverOf(MANIFOLD_BIN);
      const toyServer = serverOf(TOY_BIN);
      assert.ok(manifold && toyServer, JSON.stringify(api.servers.map((s) => s.command)));
      assert.deepStrictEqual(toyServer.hosts, ['toy']);
      assert.deepStrictEqual(toyServer.roots.map((r) => path.basename(r)), ['toy']);
      assert.ok(same(api.route(toy.uri).command, TOY_BIN));
      assert.ok(same(api.route(mod.uri).command, MANIFOLD_BIN));
      await onlyP0208(toy);
      await onlyP0208(mod);
      // Each server was sent its own host's files, and none of the other's.
      const toyUri = toy.uri.toString();
      const modUri = mod.uri.toString();
      assert.ok(serverOf(TOY_BIN).sent.includes(toyUri), 'the toy file went to the toy server');
      assert.ok(!serverOf(TOY_BIN).sent.includes(modUri), 'the mod file did not go to the toy server');
      assert.ok(serverOf(MANIFOLD_BIN).sent.includes(modUri), "the mod file went to Manifold's server");
      assert.ok(!serverOf(MANIFOLD_BIN).sent.includes(toyUri), "the toy file did not go to Manifold's server");
      assert.strictEqual(api.status.text, 'Patina: toy');
      assert.match(api.status.tooltip, /served by/);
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
        assert.ok(!s.sent.includes(scratch.uri.toString()), `not sent to ${s.command}`);
      }
      assert.match(api.status.text, /Patina: no project/);
      await vscode.commands.executeCommand('workbench.action.closeActiveEditor');
      await vscode.window.showTextDocument(toy);
    });

    it("restarts the toy's client alone when patina.hosts changes", async function () {
      const manifoldClient = serverOf(MANIFOLD_BIN).client;
      const toyClient = serverOf(TOY_BIN).client;
      const copy = path.join(path.dirname(folder('toy')), 'bin', path.basename(TOY_BIN).replace('patina', 'toy-patina'));
      await setHosts({ toy: copy });
      await waitFor('the copy serving the toy', async () => {
        await api.settled();
        const s = serverOf(copy);
        return s && s.client.isRunning();
      });
      assert.ok(!serverOf(TOY_BIN), 'the old toy server is gone');
      assert.strictEqual(toyClient.isRunning(), false);
      assert.strictEqual(serverOf(MANIFOLD_BIN).client, manifoldClient, "Manifold's client is the same one");
      assert.ok(manifoldClient.isRunning());
      assert.strictEqual(api.servers.length, 2);
      await onlyP0208(toy);
      await setHosts({ toy: TOY_BIN });
      await waitFor('the toy serving the toy again', async () => {
        await api.settled();
        const s = serverOf(TOY_BIN);
        return s && s.client.isRunning() && !serverOf(copy);
      });
      assert.strictEqual(serverOf(MANIFOLD_BIN).client, manifoldClient);
    });

    it('restarts both with "Patina: Restart language server"', async function () {
      const before = api.servers.map((s) => s.client);
      await vscode.commands.executeCommand('patina.restartServer');
      await api.settled();
      const after = api.servers;
      assert.strictEqual(after.length, 2);
      for (const s of after) {
        assert.ok(s.client.isRunning());
        assert.ok(!before.includes(s.client), `a new client for ${s.command}`);
      }
      await onlyP0208(toy);
      await onlyP0208(mod);
      assert.deepStrictEqual(errors, []);
      assert.deepStrictEqual(warnings, []);
    });
  } else {
    it('sends a toy file to no server, and says once to set patina.hosts.toy', async function () {
      toy = await open(path.join(folder('toy'), 'scripts', 'hello.pta'));
      await waitFor('the notice', () => warnings.length > 0);
      await api.settled();
      assert.strictEqual(warnings.length, 1, JSON.stringify(warnings));
      assert.match(warnings[0], /toy projects need the toy `patina`/);
      assert.match(warnings[0], /patina\.hosts\.toy/);
      assert.ok(api.route(toy.uri).refused);
      assert.strictEqual(api.route(toy.uri).command, undefined);
      assert.strictEqual(api.servers.length, 1, 'only Manifold runs');
      const manifold = serverOf(MANIFOLD_BIN);
      assert.ok(!manifold.sent.includes(toy.uri.toString()), "the toy file was not sent to Manifold's server");
      assert.ok(!manifold.roots.some((r) => path.basename(r) === 'toy'));
      assert.match(api.status.text, /Patina: toy/);
      assert.match(api.status.text, /warning/);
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
      const manifold = serverOf(MANIFOLD_BIN);
      assert.ok(manifold.client.isRunning());
      assert.ok(!manifold.sent.some((u) => u.includes('/toy/')), JSON.stringify(manifold.sent));
      await onlyP0208(mod);
    });

    it("starts the toy's server once patina.hosts.toy is set, leaving Manifold's", async function () {
      const manifoldClient = serverOf(MANIFOLD_BIN).client;
      await setHosts({ toy: TOY_BIN });
      await waitFor('the toy server', async () => {
        await api.settled();
        const s = serverOf(TOY_BIN);
        return s && s.client.isRunning();
      });
      await onlyP0208(toy);
      assert.strictEqual(serverOf(MANIFOLD_BIN).client, manifoldClient, "Manifold's client is the same one");
      assert.strictEqual(warnings.length, 1);
      assert.deepStrictEqual(errors, []);
    });
  }
});
