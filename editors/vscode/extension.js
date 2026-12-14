// Starts `leash lsp` for `.leash` files: the analyzer's remarks as the text
// is typed, hover, go to definition, the outline, formatting, completion.
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function activate() {
  const command = vscode.workspace.getConfiguration("leash").get("path") || "leash";
  client = new LanguageClient(
    "leash",
    "Leash",
    { command, args: ["lsp"] },
    { documentSelector: [{ scheme: "file", language: "leash" }] }
  );
  client.start();
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
