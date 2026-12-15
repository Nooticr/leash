// Leash for VS Code.
//
// Starts `leash lsp` for `.leash` files: the analyzer's remarks as the text
// is typed, hover, go to definition, references, rename, the outline,
// formatting and completion. Finds the `leash` command in the setting
// `leash.path`, then on the PATH, then where the installer puts it, and
// offers to install it when it is nowhere.
const vscode = require("vscode");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { execFile } = require("child_process");
const { LanguageClient, State } = require("vscode-languageclient/node");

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
  return { client: () => client };
}

function deactivate() {
  return stop();
}

module.exports = { activate, deactivate };
