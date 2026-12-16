// Not a test: draws a workflow (LEASH_SHOT_VIEW=plan, examples/triage) or a
// run (LEASH_SHOT_VIEW=run, examples/welcome and the journal named by
// LEASH_SHOT_JOURNAL) beside its code, and takes a picture of the screen.
const path = require("path");
const fs = require("fs");
const vscode = require("vscode");
const { execFileSync } = require("child_process");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function run() {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
  const examples = path.resolve(__dirname, "../../../examples");
  const runView = process.env.LEASH_SHOT_VIEW === "run";
  const name = runView ? "welcome" : "triage";
  fs.cpSync(path.join(examples, name), path.join(folder, name), { recursive: true });
  const doc = await vscode.workspace.openTextDocument(path.join(folder, name, "main.leash"));
  const editor = await vscode.window.showTextDocument(doc);
  const at = doc.positionAt(doc.getText().indexOf(runView ? "workflow welcome" : "main(subject"));
  editor.revealRange(new vscode.Range(at, at), vscode.TextEditorRevealType.AtTop);
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  for (let i = 0; i < 100 && !ext.isActive; i++) await wait(100);
  await vscode.commands.executeCommand("workbench.action.closeSidebar").then(undefined, () => {});
  await vscode.commands.executeCommand("workbench.action.closePanel").then(undefined, () => {});
  if (runView) {
    const journal = path.join(folder, name, "runs", "r.jsonl");
    fs.mkdirSync(path.dirname(journal), { recursive: true });
    fs.copyFileSync(process.env.LEASH_SHOT_JOURNAL, journal);
    await vscode.commands.executeCommand("leash.showRun", vscode.Uri.file(journal));
  } else {
    await vscode.commands.executeCommand("leash.showWorkflow");
  }
  await wait(2500);
  await vscode.commands.executeCommand("notifications.clearAll").then(undefined, () => {});
  await wait(500);
  execFileSync("import", ["-window", "root", process.env.LEASH_SHOT]);
}

module.exports = { run };
