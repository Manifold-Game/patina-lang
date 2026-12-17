// The extension in a real VS Code with no front-end: `patina.path` names a file that
// isn't there from the start, in a toy project. It says once, as an error, that no
// `patina` was found and how to install the front-end, with a button to the page that
// says so; no server starts and the status bar shows the warning; a command says it
// again rather than running; and once `patina.path` names the front-end, the toy's
// server starts. tests/integration/run.js makes the workspace.

'use strict';

const assert = require('assert');
const path = require('path');
const vscode = require('vscode');

const FRONT = process.env.PATINA_TEST_FRONT;
const NOWHERE = process.env.PATINA_TEST_NOWHERE;

/** Each error notification: its message and buttons. */
const errors = [];
vscode.window.showErrorMessage = (message, ...items) => {
  errors.push({ message: String(message), items });
  return Promise.resolve(undefined);
};
const warnings = [];
vscode.window.showWarningMessage = (message) => {
  warnings.push(String(message));
  return Promise.resolve(undefined);
};
/** The pages the extension opened. */
const opened = [];
vscode.env.openExternal = async (uri) => {
  opened.push(uri.toString());
  return true;
};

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

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

describe('Patina with no front-end', function () {
  let api;
  let doc;

  before(async function () {
    assert.ok(FRONT && NOWHERE, 'run tests/integration/run.js');
    const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
    doc = await vscode.workspace.openTextDocument(path.join(folder, 'scripts', 'hello.pta'));
    await vscode.window.showTextDocument(doc);
    api = await vscode.extensions.getExtension('manifoldgames.patina').activate();
    await api.settled();
  });

  it('says how to install the front-end, once, with a button to the page that says so', async function () {
    const shown = await waitFor('the error', () => errors[0]);
    assert.match(shown.message, /no `.*no-such-folder.*` command was found/);
    assert.match(shown.message, /Install the patina front-end/);
    assert.match(shown.message, /cargo install --path crates\/patina-cli/);
    assert.deepStrictEqual(shown.items, ['How to install patina', 'Open settings']);
    await sleep(500);
    assert.strictEqual(errors.length, 1, JSON.stringify(errors));
    assert.deepStrictEqual(warnings, []);
  });

  it('starts no server, and the status bar shows the warning', async function () {
    assert.strictEqual(api.servers.length, 0);
    assert.strictEqual(api.client, undefined);
    assert.strictEqual(api.route(doc.uri).failure, 'no-front-end');
    assert.match(api.status.text, /\$\(warning\)/);
    assert.match(api.status.tooltip, /No server: no `.*` command was found/);
  });

  it('opens the install section of the editor setup page from the button', async function () {
    errors.length = 0;
    const answered = new Promise((resolve) => {
      vscode.window.showErrorMessage = (message, ...items) => {
        errors.push({ message: String(message), items });
        resolve();
        return Promise.resolve('How to install patina');
      };
    });
    // A command says it again, rather than running.
    const before = api.runs.length;
    await vscode.commands.executeCommand('patina.check');
    await answered;
    await waitFor('the page opened', () => opened.length > 0);
    assert.match(opened[0], /editor-setup\.html#install-the-patina-command$/);
    assert.strictEqual(api.runs.length, before, 'no task ran');
    vscode.window.showErrorMessage = (message, ...items) => {
      errors.push({ message: String(message), items });
      return Promise.resolve(undefined);
    };
  });

  it("starts the toy's server once patina.path names the front-end", async function () {
    errors.length = 0;
    await vscode.workspace.getConfiguration('patina').update('path', FRONT, vscode.ConfigurationTarget.Workspace);
    await waitFor('the toy server', async () => {
      await api.settled();
      return api.client && api.client.isRunning();
    });
    assert.strictEqual(api.route(doc.uri).host, 'toy');
    assert.strictEqual(api.status.text, 'Patina: toy');
    await waitFor('P0208', () =>
      vscode.languages
        .getDiagnostics(doc.uri)
        .some((d) => (typeof d.code === 'object' ? d.code.value : d.code) === 'P0208')
    );
    assert.deepStrictEqual(errors, []);
  });
});
