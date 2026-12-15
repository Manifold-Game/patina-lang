// The extension in a real VS Code, against a `patina lsp` (the toy's or Manifold's), in
// a workspace of that host's projects alone: it starts one server, for every Patina
// file, with no error, the status bar names the host, the server's diagnostics, hover
// and formatting reach the editor,
// `patina.trace.server` traces, and each way the server can fail to start says what
// went wrong. tests/integration/run.js opens the workspace and sets `patina.path`.

'use strict';

const assert = require('assert');
const path = require('path');
const vscode = require('vscode');

const BIN = process.env.PATINA_TEST_BIN;
/** The host of the project the suite opens: `toy` or `manifold`. */
const HOST = process.env.PATINA_TEST_HOST;
const OLD = process.env.PATINA_TEST_OLD;
/** An argument this server's `lsp` refuses, and what it says when it does. */
const BAD_ARG = process.env.PATINA_TEST_BAD_ARG;
const REFUSED = process.env.PATINA_TEST_REFUSED;

// Every error notification the extension (and its language client, which shares
// this extension's `vscode`) shows, instead of showing it.
const errors = [];
vscode.window.showErrorMessage = (message) => {
  errors.push(String(message));
  return Promise.resolve(undefined);
};
// And every warning notification.
const warnings = [];
vscode.window.showWarningMessage = (message) => {
  warnings.push(String(message));
  return Promise.resolve(undefined);
};

/** Waits until `check` returns something truthy, and returns it. */
async function waitFor(what, check, ms = 60 * 1000) {
  const end = Date.now() + ms;
  for (;;) {
    const got = await check();
    if (got) {
      return got;
    }
    if (Date.now() > end) {
      throw new Error(`timed out waiting for ${what}; errors shown: ${JSON.stringify(errors)}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function patina() {
  return vscode.workspace.getConfiguration('patina');
}

async function set(key, value) {
  await patina().update(key, value, vscode.ConfigurationTarget.Workspace);
}

/** An error notification that matches `re`, once one is shown. */
function shown(re) {
  return waitFor(`an error matching ${re}`, () => errors.find((m) => re.test(m)));
}

describe('Patina in VS Code', function () {
  let api;
  let doc;

  /** Where `word` first starts in the open script. */
  function at(word) {
    return doc.positionAt(doc.getText().indexOf(word));
  }

  before(async function () {
    assert.ok(BIN, 'PATINA_TEST_BIN is set (run tests/integration/run.js)');
    const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
    doc = await vscode.workspace.openTextDocument(path.join(folder, 'scripts', 'hello.pta'));
    await vscode.window.showTextDocument(doc);
    const ext = vscode.extensions.getExtension('manifoldgames.patina');
    assert.ok(ext, 'the extension under development is loaded');
    api = await ext.activate();
  });

  it('activates and starts the server, with no error shown', async function () {
    assert.strictEqual(doc.languageId, 'patina');
    assert.ok(api.client, 'a client');
    assert.ok(api.client.isRunning(), `the client runs (state ${api.client.state})`);
    // Language client 12 wants log channels: the bug 0.1.0 shipped with.
    assert.strictEqual(typeof api.client.outputChannel.onDidChangeLogLevel, 'function');
    assert.strictEqual(typeof api.client.traceOutputChannel.onDidChangeLogLevel, 'function');
    assert.deepStrictEqual(errors, []);
    assert.deepStrictEqual(warnings, []);
  });

  it('runs one server, for every Patina file, as before there were hosts', async function () {
    await api.settled();
    const servers = api.servers;
    assert.strictEqual(servers.length, 1, JSON.stringify(servers.map((s) => s.command)));
    assert.strictEqual(servers[0].client, api.client);
    assert.ok(servers[0].catchAll, 'its document selector takes every Patina file');
    assert.deepStrictEqual(api.client.clientOptions.documentSelector, [
      { scheme: 'file', language: 'patina' },
      { scheme: 'untitled', language: 'patina' },
    ]);
    assert.strictEqual(api.route(doc.uri).host, HOST);
    assert.strictEqual(api.status.text, `Patina: ${HOST}`);
    assert.match(api.status.tooltip, /served by .*patina/i);
  });

  it('shows P0208 for a misspelt name', async function () {
    const diagnostic = await waitFor('P0208', () =>
      vscode.languages
        .getDiagnostics(doc.uri)
        .find((d) => (typeof d.code === 'object' ? d.code.value : d.code) === 'P0208')
    );
    assert.deepStrictEqual(diagnostic.range.start, at('prnt'));
  });

  it('answers hover on a name', async function () {
    const hovers = await vscode.commands.executeCommand(
      'vscode.executeHoverProvider',
      doc.uri,
      at('count').translate(0, 1)
    );
    assert.ok(hovers && hovers.length, 'a hover');
    const text = hovers
      .flatMap((h) => h.contents)
      .map((c) => (typeof c === 'string' ? c : c.value))
      .join('\n');
    assert.match(text, /count/);
  });

  it('formats a badly spaced line', async function () {
    const edits = await vscode.commands.executeCommand(
      'vscode.executeFormatDocumentProvider',
      doc.uri,
      { tabSize: 4, insertSpaces: true }
    );
    assert.ok(edits && edits.length, 'edits');
    // VS Code may split the server's edit into smaller ones: look at what they make.
    let text = doc.getText();
    const last = (e) => doc.offsetAt(e.range.start);
    for (const e of [...edits].sort((a, b) => last(b) - last(a))) {
      text = text.slice(0, doc.offsetAt(e.range.start)) + e.newText + text.slice(doc.offsetAt(e.range.end));
    }
    assert.strictEqual(text.split(/\r?\n/)[1], '    var count = 0', JSON.stringify(edits));
    assert.strictEqual(text.replace('var count = 0', 'var count=0'), doc.getText(), 'only that line changes');
  });

  it('traces the messages while patina.trace.server is on, and not after', async function () {
    const channel = api.client.traceOutputChannel;
    const traced = [];
    const write = channel.trace;
    channel.trace = (message, ...args) => {
      traced.push(String(message));
      return write.call(channel, message, ...args);
    };
    const hover = () =>
      vscode.commands.executeCommand('vscode.executeHoverProvider', doc.uri, at('count'));
    try {
      await set('trace.server', 'messages');
      await waitFor('a traced hover', async () => {
        await hover();
        return traced.some((m) => m.includes('textDocument/hover'));
      });
      await set('trace.server', 'off');
      await new Promise((resolve) => setTimeout(resolve, 500));
      traced.length = 0;
      await hover();
      await new Promise((resolve) => setTimeout(resolve, 500));
      assert.deepStrictEqual(
        traced.filter((m) => m.includes('textDocument/hover')),
        [],
        'no trace once it is off'
      );
    } finally {
      channel.trace = write;
      await set('trace.server', undefined);
    }
    assert.deepStrictEqual(errors, []);
  });

  it('says no patina was found when patina.path names no file, without throwing', async function () {
    const missing = path.join(path.dirname(BIN), 'no-such-dir', 'patina');
    await set('path', missing);
    await shown(/no `.*no-such-dir.*` command was found/);
    await api.settled();
    assert.strictEqual(api.client, undefined);
    errors.length = 0;
    await vscode.commands.executeCommand('patina.restartServer');
    await shown(/command was found/);
  });

  it('says a patina has no `lsp` only when it says so', async function () {
    errors.length = 0;
    await set('path', OLD);
    const message = await shown(/has no `lsp` command/);
    assert.match(message, /built before editor support/);
    await api.settled();
    assert.strictEqual(api.client, undefined);
  });

  it('shows what went wrong when a patina with `lsp` fails to start', async function () {
    await set('server.extraArgs', [BAD_ARG, 'x']);
    errors.length = 0;
    await set('path', BIN);
    const message = await shown({ test: (m) => m.includes(REFUSED), toString: () => REFUSED });
    assert.doesNotMatch(message, /built before editor support|has no `lsp`/);
    assert.strictEqual(api.client, undefined);
  });

  it('starts again once the settings are right', async function () {
    await set('server.extraArgs', undefined);
    await waitFor('the server running again', async () => {
      await api.settled();
      return api.client && api.client.isRunning();
    });
    errors.length = 0;
    await waitFor('P0208 again', () =>
      vscode.languages
        .getDiagnostics(doc.uri)
        .some((d) => (typeof d.code === 'object' ? d.code.value : d.code) === 'P0208')
    );
    assert.deepStrictEqual(errors, []);
  });
});
