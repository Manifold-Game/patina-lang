// The commands, buttons and tasks in a real VS Code, on one host's project (the toy's
// counter, or a Manifold mod), each with scripts/hello.pta holding one mistake (`prnt`,
// P0208) and one badly spaced line (`var count=0`): the commands are registered, the
// buttons and menus follow the active file's host, the tasks are listed, "Check
// project" fails with a Problems entry and then passes, "Format project" formats,
// "Run project" prints its ticks (the toy) or isn't offered (Manifold), "Build mod"
// and "Watch mod" run (Manifold), and the status bar's menu offers them.
//
// Every command runs through the front-end (`patina <action> <folder>`), which picks
// the host.
//
// On the toy, "Update the toy patina" runs against a throwaway repository with a fake
// cargo (tests/integration/run.js makes both, and links the toy to the checkout's
// `patina-toy` with `patina hosts link`): it finds the toy's program from the
// front-end, pulls, builds, and starts the toy's language server again; a pull that
// local changes block fails and forces nothing; and a toy linked to a `patina-toy` in
// no checkout gets a message, with "Link a build…", not a run.

'use strict';

const assert = require('assert');
const cp = require('child_process');
const fs = require('fs');
const path = require('path');
const vscode = require('vscode');
const { findCheckout } = require('../../../actions');

const HOST = process.env.PATINA_TEST_HOST;
/** The front-end, `patina.path`. */
const FRONT = process.env.PATINA_TEST_FRONT;
/** The host's program serving the project: on the toy, the throwaway checkout's, linked. */
const PROGRAM = process.env.PATINA_TEST_PROGRAM;
const UPDATE = process.env.PATINA_TEST_UPDATE;
const NO_CHECKOUT_BIN = process.env.PATINA_TEST_NO_CHECKOUT_BIN;
/** A front-end with a toy beside it, in the checkout but not its build. */
const SIDE_FRONT = process.env.PATINA_TEST_SIDE_FRONT;
const TOY = HOST === 'toy';

const shown = { error: [], warning: [], info: [] };
/** The buttons of each error shown, in order. */
const errorItems = [];
vscode.window.showErrorMessage = (message, ...items) => {
  shown.error.push(String(message));
  errorItems.push(items);
  return Promise.resolve(undefined);
};
vscode.window.showWarningMessage = (message) => {
  shown.warning.push(String(message));
  return Promise.resolve(undefined);
};
/** What the next information message answers. */
let answerInfo = () => undefined;
vscode.window.showInformationMessage = (message, ...items) => {
  shown.info.push(String(message));
  return Promise.resolve(answerInfo(String(message), items));
};
/** What the next quick pick and input box answer, and the items the last quick pick offered. */
let pick = () => undefined;
let offered = [];
vscode.window.showQuickPick = async (items) => {
  offered = await items;
  return pick(offered);
};
let typed = undefined;
vscode.window.showInputBox = async () => typed;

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

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function same(a, b) {
  return path.resolve(a).toLowerCase() === path.resolve(b).toLowerCase();
}

function code(d) {
  return typeof d.code === 'object' ? d.code.value : d.code;
}

/** Run git in `cwd` as a throwaway identity. */
function git(cwd, ...args) {
  return cp.execFileSync('git', ['-c', 'user.name=Patina Test', '-c', 'user.email=test@example.invalid', ...args], {
    cwd,
    encoding: 'utf8',
  });
}

describe(`Patina's commands and tasks on a ${HOST} project`, function () {
  let api;
  let ext;
  let doc;
  let root;

  /** The entries of `doc` from Patina's tasks (the problem matchers), not its language server. */
  function taskProblems() {
    return vscode.languages.getDiagnostics(doc.uri).filter((d) => d.source === 'patina task');
  }

  /** Run command `id` and wait for the task run it starts to finish: the run. */
  async function run(id, ...args) {
    const before = api.runs.length;
    await vscode.commands.executeCommand(id, ...args);
    const record = await waitFor(`a run of ${id}`, () => api.runs[before]);
    await waitFor(`${id} to finish`, () => record.exitCode !== undefined, 120 * 1000);
    return record;
  }

  before(async function () {
    assert.ok(HOST && FRONT && PROGRAM, 'run tests/integration/run.js');
    root = vscode.workspace.workspaceFolders[0].uri.fsPath;
    doc = await vscode.workspace.openTextDocument(path.join(root, 'scripts', 'hello.pta'));
    await vscode.window.showTextDocument(doc);
    ext = vscode.extensions.getExtension('manifoldgames.patina');
    api = await ext.activate();
    await api.settled();
    await waitFor('the server running', () => api.client && api.client.isRunning());
  });

  it('registers every command it contributes', async function () {
    const all = new Set(await vscode.commands.getCommands(true));
    const contributed = ext.packageJSON.contributes.commands.map((c) => c.command);
    for (const id of [
      'patina.check',
      'patina.run',
      'patina.runTicks',
      'patina.build',
      'patina.watch',
      'patina.fmt',
      'patina.updateToy',
      'patina.updateManifold',
      'patina.showActions',
      'patina.restartServer',
      'patina.showOutput',
    ]) {
      assert.ok(contributed.includes(id), `${id} is contributed`);
      assert.ok(all.has(id), `${id} is registered`);
    }
  });

  it("contributes the editor title's buttons for .pta files, by the active file's host", async function () {
    const title = ext.packageJSON.contributes.menus['editor/title'];
    const buttons = title.filter((m) => m.group.startsWith('navigation'));
    for (const m of title) {
      assert.match(m.when, /resourceLangId == patina/, `${m.command} is for .pta files`);
    }
    assert.deepStrictEqual(buttons.map((m) => m.command).sort(), ['patina.build', 'patina.check', 'patina.run']);
    await waitFor('the context keys', () => api.context['patina.activeHost'] === HOST);
    const keys = api.context;
    assert.strictEqual(keys['patina.activeHas.check'], true);
    assert.strictEqual(keys['patina.activeHas.run'], TOY, 'Run only for the toy');
    assert.strictEqual(keys['patina.activeHas.build'], !TOY, 'Build only for a mod');
    assert.strictEqual(keys['patina.activeHas.watch'], !TOY);
    assert.ok(
      Object.keys(keys['patina.folders.check']).some((p) => same(p, root)),
      JSON.stringify(keys['patina.folders.check'])
    );
  });

  it('lists its tasks under Run Task', async function () {
    const tasks = await vscode.tasks.fetchTasks({ type: 'patina' });
    const names = tasks.map((t) => t.name);
    const label = path.basename(root);
    assert.ok(names.includes(`check ${label}`), JSON.stringify(names));
    assert.ok(names.includes(`fmt ${label}`), JSON.stringify(names));
    assert.strictEqual(names.includes(`run ${label}`), TOY, JSON.stringify(names));
    assert.strictEqual(names.includes(`build ${label}`), !TOY, JSON.stringify(names));
    assert.strictEqual(names.includes(`watch ${label}`), !TOY, JSON.stringify(names));
    assert.ok(names.includes('update-toy') && names.includes('update-manifold'), JSON.stringify(names));
    const check = tasks.find((t) => t.name === `check ${label}`);
    assert.deepStrictEqual(check.definition, { type: 'patina', action: 'check', project: '.' });
    // Each host's form of a diagnostic, read by its own problem matcher.
    assert.deepStrictEqual(check.problemMatchers, [TOY ? '$patina' : '$patina-manifold']);
  });

  it('opens a menu of the commands from the status bar', async function () {
    assert.strictEqual(api.status.command, 'patina.showActions');
    pick = (items) => items.find((i) => /Show output/.test(i.label));
    await vscode.commands.executeCommand('patina.showActions');
    const labels = offered.map((i) => i.label.replace(/^\$\([^)]*\) /, ''));
    assert.ok(labels.includes('Check project'), JSON.stringify(labels));
    assert.ok(labels.includes('Format project'), JSON.stringify(labels));
    assert.ok(labels.includes('Show output'), JSON.stringify(labels));
    assert.ok(labels.includes('Restart language server'), JSON.stringify(labels));
    assert.strictEqual(labels.includes('Run project'), TOY, JSON.stringify(labels));
    assert.strictEqual(labels.includes('Build mod'), !TOY, JSON.stringify(labels));
    assert.strictEqual(labels.includes('Update the toy patina'), TOY, JSON.stringify(labels));
    assert.strictEqual(labels.includes("Update Manifold's patina"), !TOY, JSON.stringify(labels));
    pick = () => undefined;
  });

  it('checks the project through the front-end: a mistake fails the task, with a Problems entry of its own', async function () {
    const record = await run('patina.check');
    assert.ok(same(record.root, root), record.root);
    assert.strictEqual(record.host, HOST);
    const ran = /^.*> (\S+) check (.*)$/m.exec(record.output.replace(/\x1b\[[0-9;]*m/g, ''));
    assert.ok(ran && same(ran[1].replace(/"/g, ''), FRONT), record.output);
    assert.notStrictEqual(record.exitCode, 0, record.output);
    assert.match(record.output, /P0208/);
    const problem = await waitFor("the task's Problems entry", () => taskProblems().find((d) => code(d) === 'P0208'));
    assert.strictEqual(problem.severity, vscode.DiagnosticSeverity.Error);
    assert.deepStrictEqual(problem.range.start.line, doc.positionAt(doc.getText().indexOf('prnt')).line);
    assert.strictEqual(problem.range.start.character, doc.positionAt(doc.getText().indexOf('prnt')).character);
    // The language server's own entry stays, under its own source.
    assert.ok(
      vscode.languages.getDiagnostics(doc.uri).some((d) => d.source !== 'patina task' && code(d) === 'P0208'),
      "the language server's P0208"
    );
  });

  it('formats the project', async function () {
    const record = await run('patina.fmt');
    assert.strictEqual(record.exitCode, 0, record.output);
    const text = fs.readFileSync(doc.uri.fsPath, 'utf8');
    assert.match(text, /^ {4}var count = 0$/m, text);
  });

  it("passes on a clean project, and the next check clears the task's entries", async function () {
    const file = doc.uri.fsPath;
    fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('prnt(', 'print('));
    const record = await run('patina.check');
    assert.strictEqual(record.exitCode, 0, record.output);
    await waitFor('no task entries', () => taskProblems().length === 0);
  });

  it('runs a check from a project folder, as the explorer gives it', async function () {
    const record = await run('patina.check', vscode.Uri.file(root));
    assert.strictEqual(record.exitCode, 0, record.output);
    assert.ok(same(record.root, root));
  });

  if (TOY) {
    it('runs the project and prints its ticks', async function () {
      const record = await run('patina.run');
      assert.strictEqual(record.exitCode, 0, record.output);
      // The counter keeps its count between runs: the ticks are what tells.
      assert.match(record.output, /tick 1: count \d+/);
      assert.match(record.output, /tick 3: count \d+/);
      assert.doesNotMatch(record.output, /tick 4: count/);
    });

    it('runs it for the number of ticks typed', async function () {
      typed = '2';
      const record = await run('patina.runTicks');
      typed = undefined;
      assert.strictEqual(record.exitCode, 0, record.output);
      assert.strictEqual(record.ticks, 2);
      assert.match(record.output, /tick 2: count \d+/);
      assert.doesNotMatch(record.output, /tick 3: count/);
    });

    it('has no build or watch for a toy project', async function () {
      const before = api.runs.length;
      shown.warning.length = 0;
      await vscode.commands.executeCommand('patina.build');
      assert.match(shown.warning[0] || '', /for Manifold mods/);
      assert.strictEqual(api.runs.length, before, 'no task ran');
    });

    describe('Update the toy patina', function () {
      const checkout = () => path.join(UPDATE, 'checkout');
      const other = () => path.join(UPDATE, 'other');
      const calls = () => {
        try {
          return fs.readFileSync(path.join(UPDATE, 'cargo-calls.txt'), 'utf8').split(/\r?\n/).filter(Boolean);
        } catch {
          return [];
        }
      };

      it('finds the throwaway checkout, never this repository', function () {
        const route = api.route(doc.uri);
        assert.ok(same(route.program, PROGRAM), `the toy is run by ${route.program}`);
        assert.strictEqual(route.found, 'link');
        assert.ok(same(route.command, FRONT), 'through the front-end');
        assert.ok(same(findCheckout(PROGRAM), checkout()), findCheckout(PROGRAM));
        // The binary in no checkout has none above it: the command must not reach a real one.
        assert.strictEqual(findCheckout(NO_CHECKOUT_BIN), undefined);
      });

      it("pulls, builds, and starts the toy's language server again", async function () {
        fs.writeFileSync(path.join(other(), 'pulled.txt'), 'new upstream\n');
        git(other(), 'add', 'pulled.txt');
        git(other(), 'commit', '-q', '-m', 'upstream change');
        git(other(), 'push', '-q', 'origin', 'HEAD');
        const client = api.client;
        assert.ok(client && client.isRunning());
        shown.info.length = 0;
        const record = await run('patina.updateToy');
        assert.strictEqual(record.exitCode, 0, record.output);
        assert.ok(fs.existsSync(path.join(checkout(), 'pulled.txt')), 'pulled');
        assert.deepStrictEqual(calls(), ['build -p patina-toy --bin patina-toy'], 'built once, the toy alone');
        assert.match(record.output, /Stopped the toy's language server/);
        assert.match(record.output, /Started the toy's language server again/);
        const fresh = await waitFor('a new toy client', async () => {
          await api.settled();
          return api.client && api.client !== client && api.client.isRunning() && api.client;
        });
        assert.ok(same(api.route(doc.uri).program, PROGRAM));
        assert.ok(fresh.isRunning());
        assert.ok(shown.info.some((m) => /up to date/.test(m)), JSON.stringify(shown.info));
      });

      it('stops when local changes block the pull, and forces nothing', async function () {
        fs.writeFileSync(path.join(other(), 'README.md'), 'changed upstream\n');
        git(other(), 'commit', '-q', '-am', 'upstream README');
        git(other(), 'push', '-q', 'origin', 'HEAD');
        fs.writeFileSync(path.join(checkout(), 'README.md'), 'my local change\n');
        const client = api.client;
        const built = calls().length;
        shown.error.length = 0;
        const record = await run('patina.updateToy');
        assert.notStrictEqual(record.exitCode, 0, record.output);
        assert.match(shown.error[0] || '', /git pull --ff-only` failed/);
        assert.strictEqual(fs.readFileSync(path.join(checkout(), 'README.md'), 'utf8'), 'my local change\n');
        assert.strictEqual(calls().length, built, 'nothing built');
        await api.settled();
        assert.strictEqual(api.client, client, 'the server was left running');
        assert.ok(client.isRunning());
        git(checkout(), 'checkout', '--', 'README.md');
      });

      it("says so when the toy's program is in no checkout, with a button to link a build", async function () {
        assert.strictEqual(findCheckout(NO_CHECKOUT_BIN), undefined, 'no checkout above it');
        const link = (file) =>
          cp.execFileSync(FRONT, ['hosts', 'link', 'toy', file], { encoding: 'utf8', stdio: 'pipe' });
        link(NO_CHECKOUT_BIN);
        try {
          await waitFor('the toy run from no checkout', async () => {
            await api.settled();
            const route = api.route(doc.uri);
            return route && route.program && same(route.program, NO_CHECKOUT_BIN) && api.client && api.client.isRunning();
          });
          const before = api.runs.length;
          shown.error.length = 0;
          errorItems.length = 0;
          await vscode.commands.executeCommand('patina.updateToy');
          await waitFor('the message', () => shown.error[0]);
          assert.match(shown.error[0], /isn't in a patina-lang checkout/);
          assert.deepStrictEqual(errorItems[0], ['Link a build…', 'Open editor setup']);
          assert.strictEqual(api.runs.length, before, 'no task ran');
        } finally {
          link(PROGRAM);
          await waitFor('the checkout build linked again', async () => {
            await api.settled();
            const route = api.route(doc.uri);
            return route && route.program && same(route.program, PROGRAM) && api.client && api.client.isRunning();
          });
        }
      });

      it("offers to link the build when the toy it runs isn't the checkout's build, and links it", async function () {
        const front = (...args) => cp.execFileSync(FRONT, args, { encoding: 'utf8', stdio: 'pipe' });
        const config = vscode.workspace.getConfiguration('patina');
        front('hosts', 'unlink', 'toy');
        await config.update('path', SIDE_FRONT, vscode.ConfigurationTarget.Workspace);
        const sideToy = path.join(path.dirname(SIDE_FRONT), path.basename(PROGRAM));
        try {
          await waitFor('the toy beside the other front-end', async () => {
            await api.settled();
            const route = api.route(doc.uri);
            return route && route.program && same(route.program, sideToy) && route.found === 'sibling';
          });
          let offered;
          answerInfo = (message, items) => {
            if (/isn't the one patina runs/.test(message)) {
              offered = { message, items };
              return 'Link it';
            }
            return undefined;
          };
          const record = await run('patina.updateToy');
          assert.strictEqual(record.exitCode, 0, record.output);
          assert.match(record.output, /not this build/);
          await waitFor('the offer', () => offered);
          assert.deepStrictEqual(offered.items, ['Link it']);
          await waitFor('the build linked and serving the toy', async () => {
            await api.settled();
            const route = api.route(doc.uri);
            return route && same(route.program, PROGRAM) && route.found === 'link' && api.client && api.client.isRunning();
          });
          assert.match(front('hosts'), /toy\s+link\s/);
        } finally {
          answerInfo = () => undefined;
          await config.update('path', FRONT, vscode.ConfigurationTarget.Workspace);
        }
      });
    });
  } else {
    it('has no run for a mod: not offered, and refused when asked', async function () {
      const before = api.runs.length;
      shown.warning.length = 0;
      await vscode.commands.executeCommand('patina.run');
      assert.match(shown.warning[0] || '', /Manifold mods have no `patina run`/);
      assert.strictEqual(api.runs.length, before, 'no task ran');
      assert.strictEqual(api.context['patina.activeHas.run'], false);
      const run = ext.packageJSON.contributes.menus['editor/title'].find((m) => m.command === 'patina.run');
      assert.match(run.when, /patina\.activeHas\.run/);
    });

    it('builds the mod', async function () {
      const record = await run('patina.build');
      assert.strictEqual(record.exitCode, 0, record.output);
      assert.match(record.output, /built hello-mod|built /);
      assert.ok(fs.readdirSync(root).some((f) => f.endsWith('.component.wasm')), fs.readdirSync(root).join(', '));
    });

    it('fails a build with a mistake, with the Problems entry', async function () {
      const file = doc.uri.fsPath;
      fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('print("hello")', 'prnt("hello")'));
      const record = await run('patina.build');
      assert.notStrictEqual(record.exitCode, 0, record.output);
      await waitFor("the task's Problems entry", () => taskProblems().some((d) => code(d) === 'P0208'));
      fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('prnt("hello")', 'print("hello")'));
    });

    it('watches the mod in a terminal that stays open until stopped', async function () {
      const before = api.runs.length;
      await vscode.commands.executeCommand('patina.watch');
      const record = await waitFor('the watch run', () => api.runs[before]);
      await waitFor('watching', () => /watching/.test(record.output), 60 * 1000);
      await sleep(1000);
      assert.strictEqual(record.exitCode, undefined, 'still running');
      const execution = vscode.tasks.taskExecutions.find((e) => e.task.definition.action === 'watch');
      assert.ok(execution, 'a running watch task');
      assert.ok(execution.task.isBackground);
      execution.terminate();
      await waitFor('the watch to stop', () => record.exitCode !== undefined);
    });

    it("lists the update of Manifold's patina as a task", async function () {
      const task = api.taskFor('update-manifold');
      assert.deepStrictEqual(task.definition, { type: 'patina', action: 'update-manifold' });
      assert.ok(task.execution instanceof vscode.CustomExecution);
    });
  }
});
