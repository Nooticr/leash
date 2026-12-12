// Starts `spina lsp` for `.spina` files: the analyzer's remarks as the text
// is typed, hover, go to definition, the outline, formatting, completion.
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function activate() {
  const command = vscode.workspace.getConfiguration("spina").get("path") || "spina";
  client = new LanguageClient(
    "spina",
    "Spina",
    { command, args: ["lsp"] },
    { documentSelector: [{ scheme: "file", language: "spina" }] }
  );
  client.start();
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
