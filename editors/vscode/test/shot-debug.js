// Not a test: plays a test of examples/welcome in the debugger, stopped at
// a breakpoint on its question, with the values and the stack in the side
// bar and the run's events in the debug console, and takes a picture of the
// screen (images/debug.png).
const path = require("path");
const fs = require("fs");
const vscode = require("vscode");
const { execFileSync } = require("child_process");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function run() {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
  const examples = path.resolve(__dirname, "../../../examples");
  const program = path.join(folder, "welcome");
  fs.cpSync(path.join(examples, "welcome"), program, { recursive: true });
  const doc = await vscode.workspace.openTextDocument(path.join(program, "main.leash"));
  const editor = await vscode.window.showTextDocument(doc);
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  for (let i = 0; i < 100 && !ext.isActive; i++) await wait(100);
  const line = doc.getText().split("\n").findIndex((l) => l.includes("ask owner ->"));
  vscode.debug.addBreakpoints([new vscode.SourceBreakpoint(new vscode.Location(doc.uri, new vscode.Position(line, 0)))]);
  const at = new vscode.Position(doc.getText().split("\n").findIndex((l) => l.startsWith("workflow welcome")), 0);
  editor.revealRange(new vscode.Range(at, at), vscode.TextEditorRevealType.AtTop);
  let stopped = false;
  const t = vscode.debug.registerDebugAdapterTrackerFactory("leash", {
    createDebugAdapterTracker: () => ({
      onDidSendMessage: (m) => {
        if (m.type === "event" && m.event === "stopped") stopped = true;
      },
    }),
  });
  await vscode.commands.executeCommand("workbench.view.debug");
  await vscode.window.showTextDocument(doc, { preserveFocus: false });
  await vscode.commands.executeCommand("leash.debugTest", doc.uri, "a note that is too long is refused, then accepted");
  for (let i = 0; i < 100 && !stopped; i++) await wait(100);
  t.dispose();
  await vscode.commands.executeCommand("workbench.debug.action.focusRepl").then(undefined, () => {});
  await wait(1500);
  await vscode.window.showTextDocument(doc, { preserveFocus: false });
  editor.revealRange(new vscode.Range(at, at), vscode.TextEditorRevealType.AtTop);
  await vscode.commands.executeCommand("notifications.clearAll").then(undefined, () => {});
  await wait(1500);
  execFileSync("import", ["-window", "root", process.env.LEASH_SHOT]);
  await vscode.commands.executeCommand("workbench.action.debug.stop").then(undefined, () => {});
}

module.exports = { run };
