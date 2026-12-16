// Leash for VS Code.
//
// Starts `leash lsp` for `.leash` files: the analyzer's remarks as the text
// is typed, hover, go to definition, references, rename, the outline,
// formatting and completion. Finds the `leash` command in the setting
// `leash.path`, then on the PATH, then where the installer puts it, and
// offers to install it when it is nowhere.
//
// "Leash: Show Workflow" draws a program's workflows as a flow of steps
// (`leash plan --format json`); "Leash: Show Run" draws a run on it
// (`leash status --format json`) and follows the journal as it grows.
//
// The debugger `leash` runs `leash dap`: a test played step by step with
// its script and no model, or a workflow run for real. "Debug this test"
// stands above each `test "..." {` line.
const vscode = require("vscode");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { execFile } = require("child_process");
const { LanguageClient, State } = require("vscode-languageclient/node");
const graph = require("./graph");

const INSTALL_UNIX =
  "curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh";
const INSTALL_WINDOWS = "irm https://nooticr.github.io/leash/install.ps1 | iex";
const GUIDE = "https://nooticr.github.io/leash/book/ch01-01-installation.html";

let client;
let output;
let status;

// The `leash` command, or none when it cannot be found.
function findLeash() {
  const exe = process.platform === "win32" ? "leash.exe" : "leash";
  const set = (vscode.workspace.getConfiguration("leash").get("path") || "").trim();
  if (set) {
    if (set.includes("/") || set.includes("\\")) {
      const full = set.startsWith("~") ? path.join(os.homedir(), set.slice(1)) : set;
      return fs.existsSync(full) ? full : undefined;
    }
    return onPath(set) || onPath(set + (process.platform === "win32" ? ".exe" : ""));
  }
  const found = onPath(exe);
  if (found) return found;
  const home = process.env.LEASH_HOME || path.join(os.homedir(), ".leash");
  const installed = path.join(home, "bin", exe);
  return fs.existsSync(installed) ? installed : undefined;
}

function onPath(name) {
  for (const dir of (process.env.PATH || "").split(path.delimiter)) {
    if (!dir) continue;
    const full = path.join(dir, name);
    try {
      if (fs.statSync(full).isFile()) return full;
    } catch (_) {
      // not here
    }
  }
  return undefined;
}

function version(command) {
  return new Promise((resolve) => {
    execFile(command, ["--version"], { timeout: 10000 }, (err, stdout) =>
      resolve(err ? undefined : stdout.trim())
    );
  });
}

async function start(context) {
  if (!vscode.workspace.getConfiguration("leash").get("server.enable", true)) {
    showStatus("$(circle-slash) Leash", "The language server is off (leash.server.enable).");
    return;
  }
  const command = findLeash();
  if (!command) {
    showStatus("$(warning) Leash", "The `leash` command was not found.", "leash.install");
    const set = (vscode.workspace.getConfiguration("leash").get("path") || "").trim();
    const said = set
      ? `Leash: the command in the setting leash.path (${set}) was not found.`
      : "Leash: the `leash` command was not found, so the analyzer cannot start. Colours and snippets still work.";
    // Not awaited: the extension must finish starting while the
    // notification waits for an answer.
    vscode.window.showWarningMessage(said, "Install Leash", "Set the path", "Read the guide").then((choice) => {
      if (choice === "Install Leash") vscode.commands.executeCommand("leash.install");
      if (choice === "Set the path")
        vscode.commands.executeCommand("workbench.action.openSettings", "leash.path");
      if (choice === "Read the guide") vscode.env.openExternal(vscode.Uri.parse(GUIDE));
    });
    return;
  }
  const said = await version(command);
  output.appendLine(`starting ${command} lsp${said ? ` (${said})` : ""}`);
  client = new LanguageClient(
    "leash",
    "Leash",
    { command, args: ["lsp"] },
    {
      documentSelector: [{ scheme: "file", language: "leash" }],
      outputChannel: output,
    }
  );
  client.onDidChangeState((e) => {
    if (e.newState === State.Running)
      showStatus("$(check) Leash", `${said || command}: the analyzer is running.`, "leash.showOutput");
    if (e.newState === State.Stopped)
      showStatus("$(error) Leash", "The analyzer stopped. Click to see why.", "leash.showOutput");
  });
  context.subscriptions.push(client);
  try {
    await client.start();
  } catch (err) {
    output.appendLine(String(err));
    vscode.window.showErrorMessage(`Leash: the analyzer did not start: ${err.message || err}`);
  }
}

async function stop() {
  if (!client) return;
  const was = client;
  client = undefined;
  try {
    await was.stop();
  } catch (_) {
    // already stopped
  }
}

function showStatus(text, tooltip, command) {
  status.text = text;
  status.tooltip = tooltip;
  status.command = command;
  status.show();
}

// The folder of the program the file belongs to: the nearest folder upward
// that holds a main.leash or a workspace.leash, or else the file's own folder.
function programOf(file) {
  const roots = (vscode.workspace.workspaceFolders || []).map((f) => f.uri.fsPath);
  let dir = path.dirname(file);
  for (;;) {
    if (fs.existsSync(path.join(dir, "main.leash")) || fs.existsSync(path.join(dir, "workspace.leash")))
      return dir;
    const up = path.dirname(dir);
    if (up === dir || roots.includes(dir)) return path.dirname(file);
    dir = up;
  }
}

function inTerminal(name, line) {
  const term = vscode.window.createTerminal({ name });
  term.show();
  term.sendText(line);
}

function quote(p) {
  return process.platform === "win32" ? `"${p}"` : `'${p.replace(/'/g, "'\\''")}'`;
}

function runOnProgram(word) {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.languageId !== "leash") {
    vscode.window.showInformationMessage("Leash: open a .leash file first.");
    return;
  }
  const command = findLeash();
  if (!command) {
    vscode.commands.executeCommand("leash.install");
    return;
  }
  inTerminal(`leash ${word}`, `${quote(command)} ${word} ${quote(programOf(editor.document.uri.fsPath))}`);
}

// ---- the workflow view ----

// Runs `leash` with these words and reads what it prints as JSON.
function leashJson(args, cwd) {
  return new Promise((resolve, reject) => {
    const command = findLeash();
    if (!command) return reject(new Error("the `leash` command was not found (see the setting leash.path)"));
    execFile(command, args, { cwd, timeout: 30000, maxBuffer: 64 * 1024 * 1024 }, (err, stdout, stderr) => {
      if (err && !stdout.trim()) return reject(new Error((stderr || err.message).trim()));
      try {
        resolve(JSON.parse(stdout));
      } catch (e) {
        reject(new Error((stderr || stdout || e.message).trim()));
      }
    });
  });
}

// The open views: one for the plan, one for a run. Each knows what it
// shows and how to read it again.
const views = { workflow: undefined, run: undefined };

function openView(key, title, context) {
  let v = views[key];
  if (v) {
    v.panel.title = title;
    v.panel.reveal(vscode.ViewColumn.Beside, true);
    return v;
  }
  const panel = vscode.window.createWebviewPanel(
    `leash.${key}`,
    title,
    { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true },
    { enableScripts: true, localResourceRoots: [], retainContextWhenHidden: true }
  );
  panel.iconPath = vscode.Uri.file(path.join(context.extensionPath, "icons", "leash.svg"));
  v = { panel, data: undefined, html: undefined, ready: false, refresh: async () => {}, dispose: [] };
  views[key] = v;
  panel.webview.onDidReceiveMessage((m) => {
    if (m.type === "ready") v.ready = true;
    if (m.type === "reveal") reveal(m.file, m.line, v.cwd);
  });
  panel.onDidDispose(() => {
    for (const d of v.dispose) d();
    views[key] = undefined;
  });
  return v;
}

// Sends what the view is to draw: the first time as the page itself, then
// as a message, so that the view keeps its place.
function show(v, data) {
  v.data = data;
  if (!v.html) {
    v.html = graph.page({ cspSource: v.panel.webview.cspSource, nonce: graph.nonce(), title: data.title, data });
    v.panel.webview.html = v.html;
  } else {
    v.panel.webview.postMessage({ type: "data", data });
  }
}

async function reveal(file, line, cwd) {
  if (!file) return;
  const full = path.isAbsolute(file) ? file : path.resolve(cwd || "", file);
  const doc = await vscode.workspace.openTextDocument(full);
  const at = new vscode.Position(Math.max(0, (line || 1) - 1), 0);
  const editor = await vscode.window.showTextDocument(doc, { viewColumn: vscode.ViewColumn.One, preserveFocus: false });
  editor.selection = new vscode.Selection(at, at);
  editor.revealRange(new vscode.Range(at, at), vscode.TextEditorRevealType.InCenterIfOutsideViewport);
}

// The program of the file given, or of the editor's, or of the workspace.
function programFor(uri) {
  const file =
    (uri && uri.fsPath) ||
    (vscode.window.activeTextEditor && vscode.window.activeTextEditor.document.uri.scheme === "file"
      ? vscode.window.activeTextEditor.document.uri.fsPath
      : undefined);
  if (file && file.endsWith(".leash")) return programOf(file);
  const roots = (vscode.workspace.workspaceFolders || []).map((f) => f.uri.fsPath);
  return roots.find((r) => fs.existsSync(path.join(r, "main.leash")));
}

async function showWorkflow(context, uri) {
  const program = programFor(uri);
  if (!program) {
    vscode.window.showInformationMessage("Leash: open a .leash file first.");
    return;
  }
  const v = openView("workflow", `Workflow: ${path.basename(program)}`, context);
  v.program = program;
  v.cwd = path.dirname(program);
  v.refresh = async () => {
    const title = path.basename(v.program);
    try {
      const plan = await leashJson(["plan", v.program, "--format", "json"], v.cwd);
      show(v, { mode: "plan", title, plan });
    } catch (err) {
      show(v, { mode: "plan", title, error: err.message });
    }
  };
  await v.refresh();
  return v;
}

// The runs of a program, newest first: the journals under its `runs/`.
function journalsOf(program) {
  const out = [];
  const walk = (dir, depth) => {
    let names = [];
    try {
      names = fs.readdirSync(dir, { withFileTypes: true });
    } catch (_) {
      return;
    }
    for (const d of names) {
      const full = path.join(dir, d.name);
      if (d.isDirectory() && depth < 4) walk(full, depth + 1);
      else if (d.isFile() && d.name.endsWith(".jsonl")) out.push({ full, at: fs.statSync(full).mtimeMs });
    }
  };
  walk(path.join(program, "runs"), 0);
  return out.sort((a, b) => b.at - a.at).map((j) => j.full);
}

async function pickJournal(program) {
  const found = program ? journalsOf(program) : [];
  const browse = "$(folder-opened) Choose a journal…";
  const items = found.map((f) => ({
    label: path.basename(f),
    description: path.relative(program, path.dirname(f)),
    detail: new Date(fs.statSync(f).mtimeMs).toLocaleString(),
    file: f,
  }));
  items.push({ label: browse });
  const picked =
    items.length === 1
      ? items[0]
      : await vscode.window.showQuickPick(items, { placeHolder: "The run to show: its journal" });
  if (!picked) return undefined;
  if (picked.file) return picked.file;
  const chosen = await vscode.window.showOpenDialog({
    canSelectMany: false,
    filters: { "Leash journal": ["jsonl"] },
    defaultUri: program ? vscode.Uri.file(path.join(program, "runs")) : undefined,
  });
  return chosen && chosen[0] ? chosen[0].fsPath : undefined;
}

async function showRun(context, uri, programDir) {
  let journal = uri && uri.fsPath && uri.fsPath.endsWith(".jsonl") ? uri.fsPath : undefined;
  let program = programDir || (journal ? undefined : programFor(uri));
  if (!journal) journal = await pickJournal(program);
  if (!journal) return;
  // A journal under `runs/` is a run of the program around that folder.
  if (!program) {
    let dir = path.dirname(journal);
    while (dir !== path.dirname(dir) && !fs.existsSync(path.join(dir, "main.leash"))) dir = path.dirname(dir);
    program = fs.existsSync(path.join(dir, "main.leash")) ? dir : programFor();
  }
  const v = openView("run", `Run: ${path.basename(journal)}`, context);
  for (const d of v.dispose) d();
  v.dispose = [];
  v.program = program;
  v.journal = journal;
  v.cwd = program ? path.dirname(program) : path.dirname(journal);
  let busy = false;
  let again = false;
  v.refresh = async () => {
    // One reading at a time; a change during one asks for another after it.
    if (busy) {
      again = true;
      return;
    }
    busy = true;
    const title = `${program ? path.basename(program) : ""} · ${path.basename(journal)}`;
    try {
      const args = ["status", journal];
      if (program) args.push(program);
      args.push("--format", "json");
      const status = await leashJson(args, v.cwd);
      show(v, { mode: "run", title, status });
    } catch (err) {
      show(v, { mode: "run", title, error: err.message });
    }
    busy = false;
    if (again) {
      again = false;
      await v.refresh();
    }
  };
  // A live run: the journal grows, and the view follows it.
  let timer;
  const changed = () => {
    clearTimeout(timer);
    timer = setTimeout(() => v.refresh(), 150);
  };
  fs.watchFile(journal, { interval: 400 }, changed);
  v.dispose.push(() => {
    fs.unwatchFile(journal, changed);
    clearTimeout(timer);
  });
  await v.refresh();
  return v;
}

// ---- the debugger ----

// The tests of a file: each `test "name" {` line, with its name.
const TEST_LINE = /^\s*test\s+"((?:[^"\\]|\\.)*)"\s*\{/;

function testsIn(doc) {
  const out = [];
  for (let i = 0; i < doc.lineCount; i++) {
    const m = TEST_LINE.exec(doc.lineAt(i).text);
    if (m) out.push({ line: i, name: m[1].replace(/\\(.)/g, "$1") });
  }
  return out;
}

// A test played in the debugger: the program around the file, that test.
function debugTest(uri, name) {
  const editor = vscode.window.activeTextEditor;
  const file = (uri && uri.fsPath) || (editor && editor.document.uri.fsPath);
  if (!file || !file.endsWith(".leash")) {
    vscode.window.showInformationMessage("Leash: open a .leash file first.");
    return;
  }
  if (!name && editor) {
    // The test the cursor is in: the nearest `test` line above it.
    const here = editor.selection.active.line;
    const above = testsIn(editor.document).filter((t) => t.line <= here);
    name = above.length ? above[above.length - 1].name : undefined;
  }
  if (!name) {
    vscode.window.showInformationMessage("Leash: put the cursor in a test to debug it.");
    return;
  }
  const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(file));
  return vscode.debug.startDebugging(folder, {
    type: "leash",
    request: "launch",
    name: `Debug test "${name}"`,
    program: programOf(file),
    test: name,
  });
}

const debugLenses = {
  provideCodeLenses(doc) {
    return testsIn(doc).map(
      (t) =>
        new vscode.CodeLens(new vscode.Range(t.line, 0, t.line, 0), {
          title: "$(debug-alt-small) Debug this test",
          command: "leash.debugTest",
          arguments: [doc.uri, t.name],
        })
    );
  },
};

// A launch with no configuration debugs the test the cursor is in, or runs
// the program; a relative program is read from the workspace folder.
const debugConfigurations = {
  resolveDebugConfiguration(folder, config) {
    if (!config.type && !config.request && !config.name) {
      const editor = vscode.window.activeTextEditor;
      if (!editor || editor.document.languageId !== "leash") return config;
      const file = editor.document.uri.fsPath;
      const above = testsIn(editor.document).filter((t) => t.line <= editor.selection.active.line);
      config.type = "leash";
      config.request = "launch";
      config.program = programOf(file);
      if (above.length) {
        config.test = above[above.length - 1].name;
        config.name = `Debug test "${config.test}"`;
      } else {
        config.name = "Debug a run";
      }
    }
    if (!config.program) {
      return vscode.window.showInformationMessage("Leash: say which program to debug (`program`).").then(() => undefined);
    }
    if (!config.cwd && folder) config.cwd = folder.uri.fsPath;
    return config;
  },
};

// The adapter is `leash dap`, the command the extension found.
const debugAdapters = {
  createDebugAdapterDescriptor() {
    const command = findLeash();
    if (!command) {
      vscode.commands.executeCommand("leash.install");
      throw new Error("the `leash` command was not found (see the setting leash.path)");
    }
    return new vscode.DebugAdapterExecutable(command, ["dap"]);
  },
};

async function activate(context) {
  output = vscode.window.createOutputChannel("Leash");
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 0);
  context.subscriptions.push(output, status);

  context.subscriptions.push(
    vscode.commands.registerCommand("leash.restartServer", async () => {
      await stop();
      await start(context);
    }),
    vscode.commands.registerCommand("leash.showOutput", () => output.show(true)),
    vscode.commands.registerCommand("leash.check", () => runOnProgram("check")),
    vscode.commands.registerCommand("leash.test", () => runOnProgram("test")),
    vscode.commands.registerCommand("leash.showWorkflow", (uri) => showWorkflow(context, uri)),
    vscode.commands.registerCommand("leash.showRun", (uri, program) => showRun(context, uri, program)),
    vscode.commands.registerCommand("leash.debugTest", (uri, name) => debugTest(uri, name)),
    vscode.languages.registerCodeLensProvider({ language: "leash", scheme: "file" }, debugLenses),
    vscode.debug.registerDebugAdapterDescriptorFactory("leash", debugAdapters),
    vscode.debug.registerDebugConfigurationProvider("leash", debugConfigurations),
    // Saved: the plan, and a run drawn on it, are read again.
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (!doc.fileName.endsWith(".leash")) return;
      for (const v of Object.values(views)) {
        if (v && v.program && doc.fileName.startsWith(v.program + path.sep)) v.refresh();
      }
    }),
    { dispose: () => Object.values(views).forEach((v) => v && v.panel.dispose()) },
    vscode.commands.registerCommand("leash.install", () => {
      inTerminal("Install Leash", process.platform === "win32" ? INSTALL_WINDOWS : INSTALL_UNIX);
      vscode.window
        .showInformationMessage(
          "Leash: when the installer has finished, restart the language server.",
          "Restart now"
        )
        .then((c) => c && vscode.commands.executeCommand("leash.restartServer"));
    }),
    vscode.workspace.onDidChangeConfiguration(async (e) => {
      if (e.affectsConfiguration("leash.path") || e.affectsConfiguration("leash.server.enable")) {
        await stop();
        await start(context);
      }
    })
  );

  await start(context);
  return { client: () => client, views: () => views, graph, reveal };
}

function deactivate() {
  return stop();
}

module.exports = { activate, deactivate };
