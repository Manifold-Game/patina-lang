// "Patina: New project…" in a real VS Code, in a folder holding no project, with the
// front-end and `patina-toy` beside it, and in the new-project-two configuration
// `patina-other` too, a stand-in host that makes projects of its own
// (tests/integration/run.js makes both).
//
// The command is in the palette, the Explorer's welcome for an empty window and the
// status bar's menu. With one host it asks no host, makes the project in the folder
// the save dialog names (`patina new <folder> --host toy`), adds it to the workspace,
// shows its script, and the toy's server checks it; "Open in new window" opens the
// folder there and leaves the script for that window to show; a folder that holds
// files is refused with the host's own words. With two, a quick pick offers both, and
// the one picked makes the project.
//
// The dialogs are this test's: `showQuickPick`, `showSaveDialog` and the modal
// `showInformationMessage` answer as each test says, and `vscode.openFolder` is
// recorded rather than run, so the window under test stays open.

'use strict';

const assert = require('assert');
const fs = require('fs');
const path = require('path');
const vscode = require('vscode');

const FRONT = process.env.PATINA_TEST_FRONT;
/** The hosts beside the front-end that make projects, by id, sorted. */
const HOSTS = (process.env.PATINA_TEST_HOSTS || '').split(',').filter(Boolean);
/** A folder to make projects in. */
const MADE = process.env.PATINA_TEST_MADE;

const shown = { error: [], warning: [], info: [] };
vscode.window.showErrorMessage = (message) => {
  shown.error.push(String(message));
  return Promise.resolve(undefined);
};
vscode.window.showWarningMessage = (message) => {
  shown.warning.push(String(message));
  return Promise.resolve(undefined);
};
/** What the next information message answers (the modal "Open it?"), and each one asked. */
let answerInfo = () => undefined;
const asked = [];
vscode.window.showInformationMessage = (message, ...rest) => {
  const options = rest[0] && typeof rest[0] === 'object' ? rest.shift() : undefined;
  asked.push({ message: String(message), options, items: rest });
  shown.info.push(String(message));
  return Promise.resolve(answerInfo(String(message), rest));
};
/** What the next quick pick answers, and the items of each one shown. */
let pick = () => undefined;
const picks = [];
vscode.window.showQuickPick = async (items, options) => {
  const offered = await items;
  picks.push({ items: offered, options });
  return pick(offered);
};
/** The folder the next save dialog names, and the options of each one shown. */
let saveAs;
const dialogs = [];
vscode.window.showSaveDialog = async (options) => {
  dialogs.push(options);
  return saveAs ? vscode.Uri.file(saveAs) : undefined;
};
/** Each `vscode.openFolder` asked for: recorded, not run. */
const openedFolders = [];
const execute = vscode.commands.executeCommand;
vscode.commands.executeCommand = function (id, ...args) {
  if (id === 'vscode.openFolder') {
    openedFolders.push(args);
    return Promise.resolve(undefined);
  }
  return execute.call(vscode.commands, id, ...args);
};

async function waitFor(what, check, ms = 60 * 1000) {
  const end = Date.now() + ms;
  for (;;) {
    const got = await check();
    if (got) {
      return got;
    }
    if (Date.now() > end) {
      throw new Error(`timed out waiting for ${what}; shown: ${JSON.stringify(shown)}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function same(a, b) {
  return path.resolve(a).toLowerCase() === path.resolve(b).toLowerCase();
}

/** Clear what the dialogs recorded. */
function fresh() {
  picks.length = 0;
  dialogs.length = 0;
  asked.length = 0;
  openedFolders.length = 0;
  shown.error.length = 0;
  shown.warning.length = 0;
  shown.info.length = 0;
}

describe(`Patina: New project… with ${HOSTS.join(' and ')} beside patina`, function () {
  let api;
  let ext;

  before(async function () {
    assert.ok(FRONT && HOSTS.length && MADE, 'run tests/integration/run.js');
    ext = vscode.extensions.getExtension('manifoldgames.patina');
    api = await ext.activate();
    await api.settled();
  });

  it('is in the palette, the Explorer welcome of an empty window and the status menu', async function () {
    const contributed = ext.packageJSON.contributes;
    assert.ok(
      contributed.commands.some((c) => c.command === 'patina.newProject' && c.title === 'New project…'),
      'the command is contributed'
    );
    const all = new Set(await vscode.commands.getCommands(true));
    assert.ok(all.has('patina.newProject'), 'the command is registered');
    const welcome = (contributed.viewsWelcome || []).find((w) => w.view === 'explorer');
    assert.ok(welcome, 'an Explorer welcome');
    assert.match(welcome.contents, /\]\(command:patina\.newProject\)/);
    assert.strictEqual(welcome.when, 'workbenchState == empty');
    // The status bar's menu, opened on a Patina file of no project.
    const doc = await vscode.workspace.openTextDocument({ language: 'patina', content: '' });
    await vscode.window.showTextDocument(doc);
    fresh();
    await vscode.commands.executeCommand('patina.showActions');
    const labels = picks[0].items.map((i) => i.label.replace(/^\$\([^)]*\) /, ''));
    assert.ok(labels.includes('New project…'), JSON.stringify(labels));
    await vscode.commands.executeCommand('workbench.action.closeActiveEditor');
  });

  if (HOSTS.length === 1) {
    it('makes a project with the only host, asking none, adds it to the workspace and shows its script', async function () {
      fresh();
      const folder = path.join(MADE, 'garden');
      saveAs = folder;
      answerInfo = (message, items) => {
        assert.deepStrictEqual(items, ['Open in this window', 'Open in new window', 'Add to workspace']);
        return 'Add to workspace';
      };
      const made = await api.newProject();
      assert.ok(made, `made a project; shown: ${JSON.stringify(shown)}`);
      assert.strictEqual(picks.length, 0, 'no pick of host with one host');
      assert.strictEqual(dialogs.length, 1);
      assert.match(dialogs[0].title, /New toy project/);
      assert.strictEqual(made.host, 'toy');
      assert.ok(same(made.folder, folder));
      assert.strictEqual(
        fs.readFileSync(path.join(folder, 'patina.toml'), 'utf8'),
        '[package]\nname = "garden"\nhost = "toy"\n'
      );
      const script = path.join(folder, 'scripts', 'main.pta');
      assert.ok(same(made.file, script), made.file);
      assert.match(asked[0].message, /Patina made the toy project garden/);
      assert.strictEqual(asked[0].options.modal, true);
      await waitFor('the folder in the workspace', () =>
        (vscode.workspace.workspaceFolders || []).some((f) => same(f.uri.fsPath, folder))
      );
      const editor = vscode.window.activeTextEditor;
      assert.ok(editor && same(editor.document.uri.fsPath, script), 'the script is shown');
      // The toy's server checks it: its route is the new project's.
      await waitFor(
        'the toy serving the new script',
        async () => {
          await api.settled();
          const route = api.route(editor.document.uri);
          return route && route.host === 'toy' && route.root && same(route.root, folder) && api.client && api.client.isRunning();
        },
        90 * 1000
      );
      assert.deepStrictEqual(shown.error, []);
    });

    it('opens it in a new window, leaving the script for that window to show', async function () {
      fresh();
      const folder = path.join(MADE, 'kart');
      saveAs = folder;
      answerInfo = () => 'Open in new window';
      const made = await api.newProject();
      assert.ok(made, JSON.stringify(shown));
      assert.strictEqual(openedFolders.length, 1);
      const [uri, options] = openedFolders[0];
      assert.ok(same(uri.fsPath, folder));
      assert.deepStrictEqual(options, { forceNewWindow: true });
      const pending = api.madePending;
      assert.ok(pending && same(pending.folder, folder), JSON.stringify(pending));
      assert.ok(same(pending.file, path.join(folder, 'scripts', 'main.pta')));
      // "Open in this window" does the same, here.
      fresh();
      saveAs = path.join(MADE, 'boat');
      answerInfo = () => 'Open in this window';
      assert.ok(await api.newProject());
      assert.deepStrictEqual(openedFolders[0][1], { forceNewWindow: false });
      assert.ok(same(api.madePending.folder, path.join(MADE, 'boat')));
    });

    it('refuses a folder that holds files, in the host\'s words, and makes nothing', async function () {
      fresh();
      const folder = path.join(MADE, 'full');
      fs.mkdirSync(folder, { recursive: true });
      fs.writeFileSync(path.join(folder, 'notes.txt'), 'mine');
      saveAs = folder;
      answerInfo = () => assert.fail('nothing was made to open');
      const made = await api.newProject();
      assert.strictEqual(made, undefined);
      assert.strictEqual(shown.error.length, 1, JSON.stringify(shown));
      assert.match(shown.error[0], /^Patina: `patina new` made no project: .*full is a folder that already holds files/);
      assert.ok(!fs.existsSync(path.join(folder, 'patina.toml')));
      // A dialog closed makes nothing and says nothing.
      fresh();
      saveAs = undefined;
      assert.strictEqual(await api.newProject(), undefined);
      assert.deepStrictEqual(shown, { error: [], warning: [], info: [] });
    });
  } else {
    it('asks which host, and the one picked makes the project', async function () {
      fresh();
      const folder = path.join(MADE, 'other-game');
      saveAs = folder;
      pick = (items) => items.find((i) => i.label === 'other');
      answerInfo = () => 'Add to workspace';
      const made = await api.newProject();
      assert.ok(made, JSON.stringify(shown));
      assert.strictEqual(picks.length, 1);
      assert.deepStrictEqual(
        picks[0].items.map((i) => i.label).sort(),
        HOSTS
      );
      assert.match(picks[0].options.placeHolder, /Which host/);
      const other = picks[0].items.find((i) => i.label === 'other');
      assert.strictEqual(other.description, 'other 1');
      assert.match(other.detail, /patina-other/);
      assert.strictEqual(made.host, 'other');
      assert.ok(fs.existsSync(path.join(folder, 'other.toml')));
      const script = path.join(folder, 'src', 'start.pta');
      assert.ok(same(made.file, script), made.file);
      await waitFor('the script shown', () => {
        const e = vscode.window.activeTextEditor;
        return e && same(e.document.uri.fsPath, script);
      });
      // The toy, picked, makes a toy project.
      fresh();
      saveAs = path.join(MADE, 'toy-game');
      pick = (items) => items.find((i) => i.label === 'toy');
      answerInfo = () => undefined;
      const toy = await api.newProject();
      assert.strictEqual(toy.host, 'toy');
      assert.ok(fs.existsSync(path.join(MADE, 'toy-game', 'scripts', 'main.pta')));
      assert.strictEqual(toy.opened, undefined, 'dismissed: opened nowhere');
      // A pick dismissed makes nothing.
      fresh();
      saveAs = path.join(MADE, 'never');
      pick = () => undefined;
      assert.strictEqual(await api.newProject(), undefined);
      assert.strictEqual(dialogs.length, 0);
      assert.ok(!fs.existsSync(path.join(MADE, 'never')));
    });
  }
});
