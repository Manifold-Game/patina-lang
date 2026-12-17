// The extension's commands and tasks: make a project, check, run, build, watch and
// format one, and update the toy's or Manifold's `patina`, so that everyday work needs
// no terminal.
//
// "New project…" asks the front-end for its hosts (`patina hosts --json`), offers
// those that make projects (skipping the pick when there is one), asks for the new
// folder, and runs `patina new <folder> --host <id>`; then it opens the folder, here,
// in a new window or added to the workspace, and shows the script the host made. A
// window the folder opens in shows it when the extension starts there (`showMade`).
//
// Each command runs a task of type `patina` (`action`, `project`, `ticks` in its
// definition), which the task provider also lists under Terminal → Run Task and a
// user's `tasks.json` can name. A project's task runs `patina <action> <folder>`
// through the front-end, which picks the project's host, as a terminal would. A task
// runs in a pseudoterminal this extension drives (a `CustomExecution`): it starts the
// command itself, with the project's folder as the working folder, and writes its
// output to the terminal. That lets it:
//
// - complete the project-relative path of each diagnostic (`scripts/a.pta:3:9`) to an
//   absolute one, so the problem matchers find the file whichever project ran;
// - know each step's exit code, so "Update the toy patina" stops the toy's language
//   server before `cargo build` replaces its binary (Windows can't replace a running
//   program) and starts it again when the build ends;
// - run the same on every shell and platform, with no shell quoting.

'use strict';

const cp = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');
const vscode = require('vscode');
const A = require('./actions');
const F = require('./front');

const { MANIFOLD, TOY } = A;

/** Each run of a Patina task this session, oldest first, for the integration tests. */
const runs = [];

/** `command` and `args` as one line to show. */
function display(command, args) {
  return [command, ...args].map((a) => (/[\s"]/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a)).join(' ');
}

/** Stop `child` and every process it started. */
function killTree(child) {
  if (!child || child.exitCode !== null || child.signalCode !== null) {
    return;
  }
  if (process.platform === 'win32') {
    try {
      cp.spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true });
    } catch {
      child.kill();
    }
  } else {
    child.kill('SIGTERM');
  }
}

/**
 * A pseudoterminal that runs `steps` one after another in `cwd`, writing what each
 * prints, and closes with the first non-zero exit code (else 0). `root`, when given,
 * is the project whose diagnostics' paths it completes. `beforeStep(i, say)` runs
 * before step `i`, and `finished(code, say)` after the last, each able to write a
 * line. Ctrl+C stops the running step. `record` collects the output and exit code.
 */
function stepsTerminal({ steps, cwd, root, beforeStep, finished, record, executable }) {
  const writer = new vscode.EventEmitter();
  const closer = new vscode.EventEmitter();
  let child;
  let stopped = false;
  let done = false;
  const say = (text) => {
    record.output += text;
    writer.fire(text.replace(/\r?\n/g, '\r\n'));
  };

  /** Run one step: its exit code. */
  function runOne(step) {
    return new Promise((resolve) => {
      const run = executable(step.command, step.args);
      let settled = false;
      const end = (code) => {
        if (!settled) {
          settled = true;
          child = undefined;
          resolve(code);
        }
      };
      try {
        child = cp.spawn(run.command, run.args, { ...run.options, cwd, windowsHide: true });
      } catch (e) {
        say(`could not run ${step.command}: ${e && e.message ? e.message : e}\n`);
        end(127);
        return;
      }
      let open = 2;
      let exit;
      const closeIfDone = () => {
        if (open === 0 && exit !== undefined) {
          end(exit);
        }
      };
      for (const stream of [child.stdout, child.stderr]) {
        let partial = '';
        stream.setEncoding('utf8');
        stream.on('data', (chunk) => {
          const lines = (partial + chunk).split(/\r?\n/);
          partial = lines.pop();
          for (const line of lines) {
            say((root ? A.absolutize(line, root) : line) + '\n');
          }
        });
        stream.on('close', () => {
          if (partial) {
            say((root ? A.absolutize(partial, root) : partial) + '\n');
            partial = '';
          }
          open--;
          closeIfDone();
        });
      }
      child.on('error', (e) => {
        say(`could not run ${step.command}: ${e && e.message ? e.message : e}\n`);
        open = 0;
        exit = 127;
        closeIfDone();
      });
      child.on('exit', (code, signal) => {
        exit = code ?? (signal ? 130 : 1);
        closeIfDone();
      });
    });
  }

  async function go() {
    let code = 0;
    try {
      for (let i = 0; i < steps.length; i++) {
        if (beforeStep) {
          await beforeStep(i, say);
        }
        if (stopped) {
          code = 130;
          break;
        }
        const step = steps[i];
        say(`\x1b[2m> ${display(step.command, step.args)}\x1b[0m\n`);
        code = await runOne(step);
        if (code !== 0 || stopped) {
          code = code || 130;
          break;
        }
      }
    } catch (e) {
      say(`${e && e.message ? e.message : e}\n`);
      code = code || 1;
    }
    try {
      if (finished) {
        await finished(code, say);
      }
    } catch (e) {
      say(`${e && e.message ? e.message : e}\n`);
    }
    record.exitCode = code;
    record.resolve(code);
    if (!done) {
      done = true;
      closer.fire(code);
    }
  }

  return {
    onDidWrite: writer.event,
    onDidClose: closer.event,
    open() {
      go();
    },
    close() {
      // The terminal was closed, or the task stopped.
      stopped = true;
      done = true;
      killTree(child);
    },
    handleInput(data) {
      if (data.includes('\x03')) {
        stopped = true;
        say('^C\n');
        killTree(child);
      } else if (child && child.stdin && child.stdin.writable) {
        child.stdin.write(data.replace(/\r/g, '\n'));
      }
    },
  };
}

/** A pseudoterminal that writes `message` and closes with `code`, for a task that can't run. */
function failedTerminal(message, code, record) {
  const writer = new vscode.EventEmitter();
  const closer = new vscode.EventEmitter();
  return {
    onDidWrite: writer.event,
    onDidClose: closer.event,
    open() {
      record.output += `${message}\n`;
      writer.fire(`${message}\r\n`);
      record.exitCode = code;
      record.resolve(code);
      closer.fire(code);
    },
    close() {},
  };
}

/** A new record of a run, kept in `runs`. */
function newRecord(definition, root) {
  const record = { action: definition.action, root, ticks: definition.ticks, output: '', exitCode: undefined };
  record.done = new Promise((resolve) => {
    record.resolve = resolve;
  });
  runs.push(record);
  return record;
}

/** A button that links a host's program, and one that opens the editor setup page. */
const LINK_BUILD = 'Link a build…';
const OPEN_SETUP = 'Open editor setup';
const SHOW_OUTPUT = 'Show output';

/** Where a project just made is opened: the buttons "New project…" offers. */
const OPEN_HERE = 'Open in this window';
const OPEN_NEW_WINDOW = 'Open in new window';
const ADD_TO_WORKSPACE = 'Add to workspace';

/**
 * The key, in the extension's global state, of the script to show once a project
 * just made opens in a window (`{ folder, file, at }`), and how long it waits for one.
 */
const MADE_KEY = 'patina.newProject.show';
const MADE_MS = 10 * 60 * 1000;

/**
 * Show the script of a project "New project…" just made, if this window opened its
 * folder: what the window it was made in left in `context.globalState`. Resolves to
 * the file shown, if any.
 */
async function showMade(context) {
  const made = context.globalState.get(MADE_KEY);
  if (!made || !made.folder || !made.file) {
    return undefined;
  }
  if (Date.now() - (made.at || 0) > MADE_MS) {
    await context.globalState.update(MADE_KEY, undefined);
    return undefined;
  }
  const folders = vscode.workspace.workspaceFolders || [];
  if (!folders.some((f) => F.samePath(f.uri.fsPath, made.folder))) {
    return undefined;
  }
  await context.globalState.update(MADE_KEY, undefined);
  try {
    await vscode.window.showTextDocument(vscode.Uri.file(made.file));
    return made.file;
  } catch {
    return undefined;
  }
}

/**
 * Where "New project…" first offers to put a project: inside the first workspace
 * folder, or beside it when that folder is itself a project; else the home folder.
 * A name that isn't taken there, `my-project` or `my-project-2` and on.
 */
function newProjectPlace() {
  const first = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  let base = os.homedir();
  if (first) {
    const isProject = ['patina.toml', 'mod.toml'].some((m) => fs.existsSync(path.join(first, m)));
    base = isProject ? path.dirname(first) : first;
  }
  for (let n = 1; ; n++) {
    const candidate = path.join(base, n === 1 ? 'my-project' : `my-project-${n}`);
    if (!fs.existsSync(candidate)) {
      return candidate;
    }
  }
}

/**
 * Register the commands, the task provider and the status bar's quick pick. `host`
 * is what the extension shares with them:
 *
 * - `output`: the Patina log channel;
 * - `settled()`: resolves once the project scan and restarts asked for so far are done;
 * - `projects()`: the known projects (`{ root, host, ok, program, found, answer }`);
 * - `resolve(path)`: what `patina which` answers for a folder, or a file's folder;
 * - `whichHost(id)`: what `patina --host <id> which` answers: where host `id`'s program is;
 * - `front()`: the front-end, `{ configured, command }`, `command` its absolute path or undefined;
 * - `pause(id)`: stop host `id`'s server, and start none for it until `resume(id)`;
 *   resolves to how many it stopped;
 * - `resume(id)`: start what the open files need of it again, asking the front-end afresh;
 * - `tell(answer)`: show a failed `which` answer with the buttons that fix it;
 * - `linkBuild(id, file)`: `patina hosts link <id> <file>` (`file` picked when not given),
 *   then the answers asked again; resolves to whether it linked;
 * - `explain(message, setting)`: an error with buttons to the setup page and a setting;
 * - `executable(command, args)`: how to spawn `command`;
 * - `routeOf(uri)`: where a file went (`{ host, root, program, found, failure, loose }`), if anywhere.
 */
function register(context, host) {
  /** The workspace folder holding `root`, if any. */
  function folderOf(root) {
    return vscode.workspace.getWorkspaceFolder(vscode.Uri.file(root));
  }

  /** `project`'s folder as a task's definition names it: from its workspace folder, else absolute. */
  function definitionProject(root, folder) {
    if (folder) {
      const rel = path.relative(folder.uri.fsPath, root);
      if (!rel) {
        return '.';
      }
      if (!rel.startsWith('..') && !path.isAbsolute(rel)) {
        return rel.replace(/\\/g, '/');
      }
    }
    return root;
  }

  /** The known project whose folder is `root`, if any. */
  function knownAt(root) {
    return host.projects().find((p) => F.samePath(p.root, root));
  }

  /**
   * The project `answer` names, for `action`: `{ root, host, ok, answer }`. `ok` says
   * the front-end can run its host; `fmt` needs none, so a project whose host it can't
   * run is still formatted. Undefined when it names no project.
   */
  function projectOf(answer, action) {
    if (answer.ok && answer.project) {
      return { root: answer.project, host: answer.host, ok: true, answer };
    }
    if (!answer.project) {
      return undefined;
    }
    const formats = action === 'fmt' && !F.isFrontEndFailure(answer);
    return { root: answer.project, host: answer.host, ok: formats, answer };
  }

  /** The active editor's saved Patina file, if any. */
  function activeFile() {
    const doc = vscode.window.activeTextEditor?.document;
    return doc && doc.uri.scheme === 'file' && doc.languageId === 'patina' ? doc.uri : undefined;
  }

  /** The pseudoterminal of a project action, as the task's resolved definition asks. */
  async function projectTerminal(definition) {
    const given = A.projectFolder(definition.project, definition.base);
    const active = activeFile();
    const record = newRecord(definition, given);
    const asked = given || (active && active.fsPath);
    if (!asked) {
      return failedTerminal('patina: name the project: the task has no `project`, and no Patina file is open.', 2, record);
    }
    const answer = await host.resolve(asked);
    const project = projectOf(answer, definition.action);
    if (!project) {
      if (F.isFrontEndFailure(answer)) {
        host.tell(answer);
        return failedTerminal(`patina: ${answer.error}\n  ${answer.hint}`, 127, record);
      }
      return failedTerminal(`patina: ${asked} is in no Patina project: ${answer.error}`, 2, record);
    }
    record.root = project.root;
    record.host = project.host;
    if (project.host && !A.hostHas(project.host, definition.action)) {
      return failedTerminal(`patina: ${A.whyNot(project.host, definition.action)}`, 2, record);
    }
    if (!project.ok) {
      host.tell(answer);
      return failedTerminal(`patina: ${answer.error}${answer.hint ? `\n  ${answer.hint}` : ''}`, 2, record);
    }
    return stepsTerminal({
      steps: [{ command: host.front().command, args: A.argsFor(definition.action, project.root, definition.ticks) }],
      cwd: project.root,
      root: project.root,
      record,
      executable: host.executable,
    });
  }

  /**
   * The toy's program, from `patina --host toy which`, and the patina-lang checkout it
   * was built in: `{ toy, checkout }`; or why there is none to update: the front-end's
   * answer (`answer`), or a `message`.
   */
  async function toyCheckout() {
    const toy = await host.whichHost(TOY);
    if (!toy.ok) {
      return { answer: toy };
    }
    const checkout = A.findCheckout(toy.program);
    const runs = `The toy's patina runs ${toy.program} (${F.foundText(toy.found)})`;
    if (!checkout) {
      return {
        toy,
        message: `Patina: ${runs}, which isn't in a patina-lang checkout: no folder above it has a Cargo.toml and a .git, so there is nothing to pull and build. Build patina-toy in your checkout and link it (its target/debug).`,
      };
    }
    if (!A.isPatinaLang(checkout)) {
      return {
        toy,
        message: `Patina: ${runs}, in ${checkout}, which isn't a patina-lang checkout (it has no crates/patina-toy), so it isn't pulled or built. Build patina-toy in your patina-lang checkout and link it (its target/debug).`,
      };
    }
    return { toy, checkout };
  }

  /** Say why there is no toy checkout to update, with buttons to link a build and to the setup page. */
  function cannotUpdate(found) {
    if (found.answer) {
      return host.tell(found.answer);
    }
    return Promise.resolve(vscode.window.showErrorMessage(found.message, LINK_BUILD, OPEN_SETUP)).then(
      (choice) => {
        if (choice === LINK_BUILD) {
          return host.linkBuild(TOY);
        }
        if (choice === OPEN_SETUP) {
          return vscode.env.openExternal(vscode.Uri.parse(F.HOSTS_URL));
        }
        return undefined;
      },
      () => undefined
    );
  }

  /** Offer to link the toy built in `checkout`, `built`, so that patina and the editor run it. */
  function offerLink(built, checkout) {
    const LINK = 'Link it';
    return Promise.resolve(
      vscode.window.showInformationMessage(
        `Patina: the toy's patina is built in ${checkout}, and isn't the one patina runs. Link it (\`patina hosts link toy ${built}\`), so that patina and the editor run this build?`,
        LINK
      )
    ).then(
      (choice) => (choice === LINK ? host.linkBuild(TOY, built) : undefined),
      () => undefined
    );
  }

  /** The pseudoterminal of "Update the toy patina". */
  async function updateToyTerminal(definition) {
    const found = await toyCheckout();
    const record = newRecord(definition, found.checkout);
    if (!found.checkout) {
      cannotUpdate(found);
      return failedTerminal(found.answer ? F.message(found.answer) : found.message, 1, record);
    }
    const program = found.toy.program;
    const steps = A.updateToySteps({
      git: process.env.PATINA_VSCODE_GIT || 'git',
      cargo: process.env.PATINA_VSCODE_CARGO || 'cargo',
    });
    let paused = false;
    let stopped = 0;
    return stepsTerminal({
      steps,
      cwd: found.checkout,
      record,
      executable: host.executable,
      async beforeStep(i, say) {
        if (i === 1) {
          // Windows can't replace a running program: the toy's server stops while it builds.
          paused = true;
          stopped = await host.pause(TOY);
          if (stopped) {
            say(`Stopped the toy's language server while ${path.basename(program)} builds.\n`);
          }
        }
      },
      async finished(code, say) {
        if (paused) {
          await host.resume(TOY);
          if (stopped) {
            say(
              code === 0
                ? `Started the toy's language server again, with the new ${program}.\n`
                : `Started the toy's language server again, with the ${path.basename(program)} it had.\n`
            );
          }
        }
        if (code === 0) {
          const built = A.builtToy(found.checkout);
          if (A.offersLink(found.toy, built)) {
            say(`patina runs ${program} (${F.foundText(found.toy.found)}) for the toy, not this build, ${built}.\n`);
            offerLink(built, found.checkout);
          } else {
            vscode.window.showInformationMessage(`Patina: the toy's patina is up to date (${found.checkout}).`);
          }
        } else if (!paused) {
          vscode.window.showErrorMessage(
            `Patina: \`git pull --ff-only\` failed in ${found.checkout}, so nothing was built: the terminal says why. If you have local changes, commit or stash them and try again; nothing was forced.`
          );
        } else {
          vscode.window.showErrorMessage(
            `Patina: building the toy's patina failed in ${found.checkout}: the terminal says why. The language server runs the patina it had.`
          );
        }
      },
    });
  }

  /** The pseudoterminal of "Update Manifold's patina": the installer, then Manifold's server again. */
  function updateManifoldTerminal(definition) {
    const record = newRecord(definition, undefined);
    const before = host.front().command;
    const installer = A.installerCommand(process.platform);
    let stopped = 0;
    return stepsTerminal({
      steps: [installer],
      cwd: os.homedir(),
      record,
      executable: host.executable,
      async beforeStep(_, say) {
        stopped = await host.pause(MANIFOLD);
        if (stopped) {
          say("Stopped Manifold's language server while the installer runs.\n");
        }
      },
      async finished(code, say) {
        await host.resume(MANIFOLD);
        if (code !== 0) {
          vscode.window.showErrorMessage("Patina: Manifold's installer failed: the terminal says why.");
        } else if (!before) {
          say('Restart VS Code so that it finds `patina` on the PATH the installer changed.\n');
          vscode.window.showInformationMessage(
            "Patina: Manifold's patina is installed, and its folder is on your PATH. Restart VS Code (close every window) so it finds it."
          );
        } else {
          if (stopped) {
            say("Started Manifold's language server again.\n");
          }
          vscode.window.showInformationMessage("Patina: Manifold's patina is up to date.");
        }
      },
    });
  }

  /** A task for `definition` in `scope`, named `name`, on a project of `projectHost` (if known). */
  function makeTask(definition, scope, name, projectHost) {
    const folder = scope && typeof scope === 'object' ? scope : undefined;
    const execution = new vscode.CustomExecution(async (resolved) => {
      const d = { ...definition, ...resolved, base: folder?.uri.fsPath };
      if (d.action === 'update-toy') {
        return updateToyTerminal(d);
      }
      if (d.action === 'update-manifold') {
        return updateManifoldTerminal(d);
      }
      return projectTerminal(d);
    });
    const task = new vscode.Task(
      definition,
      scope || vscode.TaskScope.Workspace,
      name,
      A.TASK_TYPE,
      execution,
      A.problemMatchersFor(definition.action, projectHost)
    );
    const action = A.PROJECT_ACTIONS[definition.action];
    task.isBackground = !!(action && action.background);
    if (definition.action === 'check' || definition.action === 'build') {
      task.group = vscode.TaskGroup.Build;
    }
    task.presentationOptions = {
      reveal: vscode.TaskRevealKind.Always,
      panel: vscode.TaskPanelKind.Dedicated,
      clear: true,
      showReuseMessage: true,
    };
    return task;
  }

  /** The task of `action` on `project`, run for `ticks` ticks when given. */
  function projectTask(action, project, ticks) {
    const folder = folderOf(project.root);
    const definition = { type: A.TASK_TYPE, action, project: definitionProject(project.root, folder) };
    if (ticks) {
      definition.ticks = ticks;
    }
    return makeTask(
      definition,
      folder,
      A.taskName(action, A.projectLabel(project.root, folder?.uri.fsPath), ticks),
      project.host
    );
  }

  /** The task of an update action. */
  function updateTask(action) {
    return makeTask({ type: A.TASK_TYPE, action }, vscode.TaskScope.Workspace, action);
  }

  /**
   * A command's project: the folder or file it was given, the active file's, or one
   * picked. Undefined, having said why, when there is none.
   */
  async function targetProject(arg, action) {
    await host.settled();
    const uri = arg instanceof vscode.Uri ? arg : undefined;
    if (uri && uri.scheme === 'file') {
      const answer = await host.resolve(uri.fsPath);
      const project = projectOf(answer, action);
      if (!project) {
        if (F.isFrontEndFailure(answer)) {
          host.tell(answer);
        } else {
          vscode.window.showWarningMessage(`Patina: ${uri.fsPath} is in no Patina project: ${answer.error}.`);
        }
      }
      return project;
    }
    const active = activeFile();
    if (active) {
      const answer = await host.resolve(active.fsPath);
      const project = projectOf(answer, action);
      if (project) {
        return project;
      }
      if (F.isFrontEndFailure(answer)) {
        host.tell(answer);
        return undefined;
      }
    }
    const candidates = host
      .projects()
      .filter((p) => A.hostHas(p.host, action))
      .sort((a, b) => a.root.localeCompare(b.root));
    if (!candidates.length) {
      const any = host.projects().length;
      vscode.window.showWarningMessage(
        any
          ? `Patina: no project in this workspace has ${A.PROJECT_ACTIONS[action].title.toLowerCase()}.`
          : 'Patina: there is no Patina project in this workspace: a folder with a patina.toml or a mod.toml.'
      );
      return undefined;
    }
    const chosen = (p) => projectOf(p.answer, action) || p;
    if (candidates.length === 1) {
      return chosen(candidates[0]);
    }
    const picked = await vscode.window.showQuickPick(
      candidates.map((p) => ({
        label: A.projectLabel(p.root, folderOf(p.root)?.uri.fsPath),
        description: p.host,
        detail: p.root,
        project: p,
      })),
      { placeHolder: `${A.PROJECT_ACTIONS[action].title}: which project?` }
    );
    return picked ? chosen(picked.project) : undefined;
  }

  /** Run `action` on the project `arg` names (or the active or picked one). The run's record, once it starts. */
  async function runAction(action, arg, ticks) {
    const project = await targetProject(arg, action);
    if (!project) {
      return undefined;
    }
    if (project.host && !A.hostHas(project.host, action)) {
      vscode.window.showWarningMessage(`Patina: ${A.whyNot(project.host, action)}`);
      return undefined;
    }
    if (!project.ok) {
      host.tell(project.answer);
      return undefined;
    }
    return vscode.tasks.executeTask(projectTask(action, project, ticks));
  }

  /** Ask how many ticks to run, then run the project that long. */
  async function runTicks(arg) {
    const typed = await vscode.window.showInputBox({
      title: 'Patina: Run project for N ticks',
      prompt: 'How many ticks to run (`patina run --ticks <n>`)',
      value: '10',
      validateInput: (text) => (A.parseTicks(text) ? undefined : 'A whole number of ticks, 1 or more'),
    });
    const ticks = A.parseTicks(typed);
    if (!ticks) {
      return undefined;
    }
    return runAction('run', arg, ticks);
  }

  async function updateToy() {
    const found = await toyCheckout();
    if (!found.checkout) {
      cannotUpdate(found);
      return undefined;
    }
    return vscode.tasks.executeTask(updateTask('update-toy'));
  }

  function updateManifold() {
    return vscode.tasks.executeTask(updateTask('update-manifold'));
  }

  /**
   * "New project…": the host (picked when several make projects), the folder, then
   * `patina new <folder> --host <id>`, then where to open it. Resolves to
   * `{ folder, host, file, opened }` once made, else undefined, having said why.
   */
  async function newProject() {
    const front = host.front();
    if (!front.command) {
      host.tell(F.readWhich({}, { configured: front.configured }));
      return undefined;
    }
    const found = await F.hosts(front.command, { configured: front.configured });
    if (!found.ok) {
      host.tell(found);
      return undefined;
    }
    for (const h of found.hosts.filter((x) => x.error)) {
      host.output.info(`patina hosts: ${h.program} (${h.id}) can't be run: ${h.error}`);
    }
    const makers = found.hosts.filter(F.makesProjects);
    if (!makers.length) {
      host.tell(F.noMaker(found.hosts));
      return undefined;
    }
    let chosen = makers[0];
    if (makers.length > 1) {
      const picked = await vscode.window.showQuickPick(
        makers.map((h) => ({
          label: h.id,
          description: (h.version || '').split(/\r?\n/)[0],
          detail: `${h.program} (${F.foundText(h.found)})`,
          host: h,
        })),
        { title: 'Patina: New project', placeHolder: 'Which host is the project for?' }
      );
      if (!picked) {
        return undefined;
      }
      chosen = picked.host;
    }
    const uri = await vscode.window.showSaveDialog({
      title: `Patina: New ${chosen.id} project: the new project's folder`,
      saveLabel: 'Create project',
      defaultUri: vscode.Uri.file(newProjectPlace()),
    });
    if (!uri) {
      return undefined;
    }
    const folder = uri.fsPath;
    host.output.info(`Running ${front.command} new ${folder} --host ${chosen.id}`);
    const made = await F.newProject(front.command, folder, chosen.id);
    if (made.output) {
      host.output.info(made.output);
    }
    if (!made.ok) {
      const choice = await Promise.resolve(
        vscode.window.showErrorMessage(`Patina: \`patina new\` made no project: ${made.said}`, SHOW_OUTPUT)
      ).then(
        (c) => c,
        () => undefined
      );
      if (choice === SHOW_OUTPUT) {
        host.output.show(true);
      }
      return undefined;
    }
    const file = F.madeScript(folder);
    const opened = await openMade(folder, file, chosen.id);
    return { folder, host: chosen.id, file, opened };
  }

  /**
   * Offer where to open the project just made at `folder`, and open it: here or in a
   * new window (which shows `file` once its extension starts, see `showMade`), or added
   * to the workspace, `file` shown at once. Resolves to the choice, if any.
   */
  async function openMade(folder, file, id) {
    const folders = vscode.workspace.workspaceFolders || [];
    const choices = folders.length ? [OPEN_HERE, OPEN_NEW_WINDOW, ADD_TO_WORKSPACE] : [OPEN_HERE, OPEN_NEW_WINDOW];
    const choice = await Promise.resolve(
      vscode.window.showInformationMessage(
        `Patina made the ${id} project ${path.basename(folder)}. Open it?`,
        { modal: true, detail: folder },
        ...choices
      )
    ).then(
      (c) => c,
      () => undefined
    );
    const uri = vscode.Uri.file(folder);
    if (choice && file) {
      // For the window that opens it: a new one, this one reloaded, or this one's
      // extensions restarted to add a folder to a window of one.
      await context.globalState.update(MADE_KEY, { folder, file, at: Date.now() });
    }
    if (choice === OPEN_HERE || choice === OPEN_NEW_WINDOW) {
      await vscode.commands.executeCommand('vscode.openFolder', uri, { forceNewWindow: choice === OPEN_NEW_WINDOW });
    } else if (choice === ADD_TO_WORKSPACE) {
      if (!folders.some((f) => F.samePath(f.uri.fsPath, folder))) {
        const added = new Promise((resolve) => {
          const sub = vscode.workspace.onDidChangeWorkspaceFolders(() => {
            sub.dispose();
            resolve();
          });
          setTimeout(resolve, 10 * 1000);
        });
        vscode.workspace.updateWorkspaceFolders(folders.length, 0, { uri });
        await added;
      }
      await showMade(context);
    }
    return choice;
  }

  /** The status bar's menu: the actions on the active file's project, and the rest. */
  async function showActions() {
    const uri = activeFile();
    const route = uri ? host.routeOf(uri) : undefined;
    const items = [];
    if (route && route.failure) {
      const answer = route.failure;
      if (answer.host && F.remedies(answer).includes('link')) {
        items.push({
          label: `$(link) Link a build of patina-${answer.host}…`,
          detail: F.message(answer),
          run: () => host.linkBuild(answer.host),
        });
      } else {
        items.push({ label: '$(warning) Why this file has no server', detail: F.message(answer), run: () => host.tell(answer) });
      }
    }
    const icons = { check: 'check', run: 'play', build: 'package', watch: 'eye', fmt: 'list-flat' };
    const active = route && route.host;
    const hosts = active ? [active] : [...new Set(host.projects().map((p) => p.host))];
    for (const action of Object.keys(A.PROJECT_ACTIONS)) {
      if (!hosts.some((h) => A.hostHas(h, action))) {
        continue;
      }
      const a = A.PROJECT_ACTIONS[action];
      items.push({
        label: `$(${icons[action]}) ${a.title}`,
        description: route && route.root ? A.projectLabel(route.root, folderOf(route.root)?.uri.fsPath) : undefined,
        command: a.command,
      });
      if (action === 'run') {
        items.push({ label: '$(play) Run project for N ticks…', command: 'patina.runTicks' });
      }
    }
    for (const [, u] of Object.entries(A.UPDATE_ACTIONS)) {
      if (!active || active === u.host) {
        items.push({ label: `$(cloud-download) ${u.title}`, command: u.command });
      }
    }
    items.push({ label: '$(new-folder) New project…', command: 'patina.newProject' });
    items.push({ label: '$(debug-restart) Restart language server', command: 'patina.restartServer' });
    items.push({ label: '$(output) Show output', command: 'patina.showOutput' });
    const picked = await vscode.window.showQuickPick(items, { placeHolder: 'Patina' });
    if (!picked) {
      return undefined;
    }
    if (picked.run) {
      return picked.run();
    }
    const takesFile =
      Object.values(A.PROJECT_ACTIONS).some((a) => a.command === picked.command) || picked.command === 'patina.runTicks';
    return vscode.commands.executeCommand(picked.command, ...(takesFile && uri ? [uri] : []));
  }

  const provider = {
    provideTasks() {
      const tasks = [];
      const projects = host
        .projects()
        .filter((p) => p.host)
        .sort((a, b) => a.root.localeCompare(b.root));
      for (const project of projects) {
        for (const action of A.actionsFor(project.host)) {
          tasks.push(projectTask(action, project));
        }
      }
      for (const action of Object.keys(A.UPDATE_ACTIONS)) {
        tasks.push(updateTask(action));
      }
      return tasks;
    },
    resolveTask(task) {
      const d = task.definition;
      if (!d || d.type !== A.TASK_TYPE || (!A.PROJECT_ACTIONS[d.action] && !A.UPDATE_ACTIONS[d.action])) {
        return undefined;
      }
      const folder = task.scope && typeof task.scope === 'object' ? task.scope.uri.fsPath : undefined;
      const root = A.projectFolder(d.project, folder);
      return makeTask(d, task.scope, task.name, root ? knownAt(root)?.host : undefined);
    },
  };

  context.subscriptions.push(
    vscode.tasks.registerTaskProvider(A.TASK_TYPE, provider),
    vscode.commands.registerCommand('patina.check', (arg) => runAction('check', arg)),
    vscode.commands.registerCommand('patina.run', (arg) => runAction('run', arg)),
    vscode.commands.registerCommand('patina.runTicks', (arg) => runTicks(arg)),
    vscode.commands.registerCommand('patina.build', (arg) => runAction('build', arg)),
    vscode.commands.registerCommand('patina.watch', (arg) => runAction('watch', arg)),
    vscode.commands.registerCommand('patina.fmt', (arg) => runAction('fmt', arg)),
    vscode.commands.registerCommand('patina.updateToy', updateToy),
    vscode.commands.registerCommand('patina.updateManifold', updateManifold),
    vscode.commands.registerCommand('patina.newProject', newProject),
    vscode.commands.registerCommand('patina.showActions', showActions)
  );

  return {
    runs,
    /** "New project…" itself, resolving to what it made: for the tests. */
    newProject,
    /** The task `action` would run, on `project` when it takes one: for the tests. */
    taskFor(action, project) {
      return A.UPDATE_ACTIONS[action] ? updateTask(action) : projectTask(action, project);
    },
  };
}

module.exports = { register, runs, showMade, MADE_KEY };
