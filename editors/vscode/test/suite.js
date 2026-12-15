// Runs inside VS Code: opens a Leash program and asks the analyzer what an
// editor asks it.
const assert = require("assert");
const path = require("path");
const vscode = require("vscode");

function until(what, test, ms = 30000) {
  const start = Date.now();
  return new Promise((resolve, reject) => {
    const tick = async () => {
      let got;
      try {
        got = await test();
      } catch (_) {
        got = undefined;
      }
      if (got) return resolve(got);
      if (Date.now() - start > ms) return reject(new Error(`timed out waiting for ${what}`));
      setTimeout(tick, 200);
    };
    tick();
  });
}

const checks = [];
function check(name, fn) {
  checks.push([name, fn]);
}

let doc;
let editor;
const folder = () => vscode.workspace.workspaceFolders[0].uri.fsPath;

check("the file is Leash, and the extension is active", async () => {
  doc = await vscode.workspace.openTextDocument(path.join(folder(), "desk", "main.leash"));
  editor = await vscode.window.showTextDocument(doc);
  assert.strictEqual(doc.languageId, "leash");
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  assert.ok(ext, "extension nooticr.leashlang is installed");
  await until("activation", () => ext.isActive);
  await until("the server", () => ext.exports.client() && ext.exports.client().isRunning());
});

check("a correct program has no errors", async () => {
  await new Promise((r) => setTimeout(r, 1500));
  const errors = vscode.languages
    .getDiagnostics(doc.uri)
    .filter((d) => d.severity === vscode.DiagnosticSeverity.Error);
  assert.deepStrictEqual(errors.map((d) => d.message), []);
});

check("an error typed is shown under the text", async () => {
  const at = doc.getText().indexOf("return note");
  await editor.edit((e) =>
    e.replace(new vscode.Range(doc.positionAt(at), doc.positionAt(at + "return note".length)), "return nowt")
  );
  const errs = await until("an error", () => {
    const d = vscode.languages
      .getDiagnostics(doc.uri)
      .filter((x) => x.severity === vscode.DiagnosticSeverity.Error);
    return d.length ? d : undefined;
  });
  console.log("    error shown:", errs[0].message, "at line", errs[0].range.start.line + 1);
  assert.ok(errs.some((d) => /nowt/.test(d.message)), errs.map((d) => d.message).join(" | "));
  await vscode.commands.executeCommand("undo");
  await until("the error to go", () =>
    vscode.languages.getDiagnostics(doc.uri).every((x) => x.severity !== vscode.DiagnosticSeverity.Error)
  );
});

check("a did-you-mean comes with its quick fix", async () => {
  const at = doc.getText().indexOf("note.words <= 40") + "note.".length;
  await editor.edit((e) => e.replace(new vscode.Range(doc.positionAt(at), doc.positionAt(at + 5)), "wrds"));
  const d = await until("the remark", () =>
    vscode.languages.getDiagnostics(doc.uri).find((x) => /did you mean/.test(x.message))
  );
  assert.strictEqual(doc.getText(d.range), ".wrds");
  const actions = await vscode.commands.executeCommand("vscode.executeCodeActionProvider", doc.uri, d.range);
  const fix = actions.find((a) => a.title === "Change to `words`");
  assert.ok(fix, actions.map((a) => a.title).join(","));
  await vscode.workspace.applyEdit(fix.edit);
  assert.ok(doc.getText().includes("note.words <= 40"));
  await until("the remark to go", () =>
    vscode.languages.getDiagnostics(doc.uri).every((x) => x.severity !== vscode.DiagnosticSeverity.Error)
  );
});

check("hover says what a name is", async () => {
  const at = doc.positionAt(doc.getText().indexOf("writer") + 2);
  const hovers = await until("a hover", async () => {
    const h = await vscode.commands.executeCommand("vscode.executeHoverProvider", doc.uri, at);
    return h && h.length ? h : undefined;
  });
  const text = hovers.map((h) => h.contents.map((c) => c.value || String(c)).join(" ")).join(" ");
  console.log("    hover:", text.replace(/\s+/g, " ").slice(0, 100));
  assert.ok(text.length > 0);
});

check("go to definition finds the agent", async () => {
  const use = doc.getText().indexOf("agent: writer") + "agent: ".length + 1;
  const defs = await vscode.commands.executeCommand(
    "vscode.executeDefinitionProvider",
    doc.uri,
    doc.positionAt(use)
  );
  assert.ok(defs && defs.length, "a definition");
  const d = defs[0];
  const range = d.range || d.targetRange;
  assert.strictEqual(range.start.line, doc.positionAt(doc.getText().indexOf("agent writer")).line);
});

check("the outline lists the workflow", async () => {
  const symbols = await vscode.commands.executeCommand("vscode.executeDocumentSymbolProvider", doc.uri);
  const names = JSON.stringify(symbols.map((s) => s.name));
  console.log("    outline:", names);
  assert.ok(/welcome/.test(names));
});

check("completion after a dot offers what a text has", async () => {
  const at = doc.getText().indexOf("note.contains(name)") + "note.".length;
  const list = await vscode.commands.executeCommand(
    "vscode.executeCompletionItemProvider",
    doc.uri,
    doc.positionAt(at),
    "."
  );
  const labels = list.items.map((i) => (typeof i.label === "string" ? i.label : i.label.label));
  console.log("    completion:", labels.slice(0, 8).join(", "), "…");
  assert.ok(labels.includes("words") || labels.includes("contains"), labels.join(","));
});

check("formatting gives edits or none, without error", async () => {
  const edits = await vscode.commands.executeCommand("vscode.executeFormatDocumentProvider", doc.uri, {
    tabSize: 2,
    insertSpaces: true,
  });
  assert.ok(edits === undefined || Array.isArray(edits));
});

check("rename changes every place", async () => {
  const at = doc.positionAt(doc.getText().indexOf("writer") + 1);
  const edit = await vscode.commands.executeCommand("vscode.executeDocumentRenameProvider", doc.uri, at, "scribe");
  const n = edit.get(doc.uri).length;
  console.log("    rename: writer -> scribe at", n, "place(s)");
  assert.ok(n >= 2);
});

check("the snippets are there", async () => {
  const list = await vscode.commands.executeCommand(
    "vscode.executeCompletionItemProvider",
    doc.uri,
    new vscode.Position(0, 0)
  );
  const labels = list.items
    .filter((i) => i.kind === vscode.CompletionItemKind.Snippet)
    .map((i) => (typeof i.label === "string" ? i.label : i.label.label));
  assert.ok(labels.includes("workflow") && labels.includes("task"), labels.join(","));
});

check("the commands are registered", async () => {
  const all = await vscode.commands.getCommands(true);
  for (const c of ["leash.restartServer", "leash.check", "leash.test", "leash.install", "leash.showOutput"])
    assert.ok(all.includes(c), c);
});

check("the server restarts", async () => {
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  await vscode.commands.executeCommand("leash.restartServer");
  await until("the server again", () => ext.exports.client() && ext.exports.client().isRunning());
});

async function run() {
  let failed = 0;
  for (const [name, fn] of checks) {
    try {
      await fn();
      console.log(`  ok    ${name}`);
    } catch (err) {
      failed++;
      console.log(`  FAIL  ${name}: ${err.message}`);
    }
  }
  console.log(`${checks.length} check(s), ${failed} failed`);
  if (failed) throw new Error(`${failed} check(s) failed`);
}

module.exports = { run };
