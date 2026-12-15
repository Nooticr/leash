// Not a test: opens the desk example with a mistake in it, shows the
// analyzer's remark, and takes a picture of the screen (for the README).
const path = require("path");
const vscode = require("vscode");
const { execFileSync } = require("child_process");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function run() {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
  const doc = await vscode.workspace.openTextDocument(path.join(folder, "desk", "main.leash"));
  const editor = await vscode.window.showTextDocument(doc);
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  for (let i = 0; i < 200 && !(ext.isActive && ext.exports.client() && ext.exports.client().isRunning()); i++) await wait(100);
  const text = doc.getText();
  const at = text.indexOf("note.words <= 40");
  await editor.edit((e) => e.replace(new vscode.Range(doc.positionAt(at), doc.positionAt(at + 10)), "note.wrds "));
  for (let i = 0; i < 100 && !vscode.languages.getDiagnostics(doc.uri).length; i++) await wait(100);
  const pos = doc.positionAt(at + 6);
  editor.selection = new vscode.Selection(pos, pos);
  await vscode.window.showTextDocument(doc);
  editor.revealRange(new vscode.Range(pos, pos), vscode.TextEditorRevealType.InCenter);
  await vscode.commands.executeCommand("workbench.action.closeSidebar").then(undefined, () => {});
  await vscode.commands.executeCommand("workbench.action.closePanel").then(undefined, () => {});
  await wait(800);
  await vscode.commands.executeCommand("notifications.clearAll").then(undefined, () => {});
  await wait(300);
  await vscode.commands.executeCommand("editor.action.showHover");
  await wait(1500);
  execFileSync("import", ["-window", "root", process.env.LEASH_SHOT]);
}

module.exports = { run };
