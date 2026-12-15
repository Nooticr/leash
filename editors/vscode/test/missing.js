// Runs inside VS Code with no `leash` on the PATH nor in ~/.leash: the file
// is still Leash, coloured, with its snippets, and the extension says what
// is missing instead of failing.
const assert = require("assert");
const path = require("path");
const vscode = require("vscode");

async function run() {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
  const doc = await vscode.workspace.openTextDocument(path.join(folder, "desk", "main.leash"));
  await vscode.window.showTextDocument(doc);
  assert.strictEqual(doc.languageId, "leash");
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  for (let i = 0; i < 100 && !ext.isActive; i++) await new Promise((r) => setTimeout(r, 100));
  assert.ok(ext.isActive, "the extension is active");
  assert.strictEqual(ext.exports.client(), undefined, "no server was started");
  // Snippets load a moment after the file opens.
  let snippets = false;
  for (let i = 0; i < 50 && !snippets; i++) {
    const list = await vscode.commands.executeCommand(
      "vscode.executeCompletionItemProvider",
      doc.uri,
      new vscode.Position(0, 0)
    );
    snippets = list.items.some((i) => i.kind === vscode.CompletionItemKind.Snippet);
    if (!snippets) await new Promise((r) => setTimeout(r, 200));
  }
  assert.ok(snippets, "snippets");
  console.log("  ok    without leash: Leash file, snippets, no server, no crash");
}

module.exports = { run };
