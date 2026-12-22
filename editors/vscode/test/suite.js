// Runs inside VS Code: opens a Leash program and asks the analyzer what an
// editor asks it.
const assert = require("assert");
const path = require("path");
const { execFileSync } = require("child_process");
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
  for (const c of [
    "leash.restartServer",
    "leash.check",
    "leash.test",
    "leash.install",
    "leash.showOutput",
    "leash.showWorkflow",
    "leash.showRun",
  ])
    assert.ok(all.includes(c), c);
});

// A plan as `leash plan --format json` gives it: a task, an if with its
// two branches, an ask in one of them.
const SAMPLE = {
  plan: "0123456789abcdef",
  workflows: [
    {
      addr: "1",
      name: "main",
      kind: "workflow",
      file: "/p/main.leash",
      line: 3,
      default: true,
      steps: [
        { addr: "1.1", name: "sort", kind: "task", file: "/p/main.leash", line: 5, agent: "desk", ensure: 2, ensures: ["a", "b"], tools: ["web"], children: [] },
        {
          addr: "1",
          name: "if n > 1",
          kind: "if",
          condition: "n > 1",
          seq: 1,
          file: "/p/main.leash",
          line: 9,
          children: [
            { addr: "1", name: "n > 1", kind: "branch", file: "/p/main.leash", line: 9, children: [
              { addr: "1.2", name: "go", kind: "ask", role: "owner", type: "Approval", label: "<Go?>", file: "/p/main.leash", line: 10, children: [] },
            ] },
            { addr: "1", name: "else", kind: "branch", file: "/p/main.leash", line: 12, children: [] },
          ],
        },
      ],
    },
  ],
};

check("the view's page is built from the plan's JSON, safe and offline", async () => {
  const { graph } = vscode.extensions.getExtension("nooticr.leashlang").exports;
  const html = graph.page({ cspSource: "vscode-webview://x", nonce: "N0NCE", title: "p", data: { mode: "plan", title: "p", plan: SAMPLE } });
  const csp = html.match(/Content-Security-Policy" content="([^"]*)"/)[1];
  assert.ok(csp.includes("default-src 'none'"), csp);
  assert.ok(csp.includes("script-src 'nonce-N0NCE'"), csp);
  assert.ok(!/https?:/.test(csp), csp);
  assert.ok(html.includes('<script nonce="N0NCE">') && html.includes('<style nonce="N0NCE">'));
  assert.ok(!/ on[a-z]+="/.test(html), "no inline handler");
  // The script the webview runs is whole: it compiles.
  const script = html.match(/<script nonce="N0NCE">([\s\S]*)<\/script>/)[1];
  new Function(script);
  const flow = graph.draw({ mode: "plan", workflow: SAMPLE.workflows[0] });
  assert.ok(flow.includes('data-file="/p/main.leash" data-line="5"'), flow);
  assert.ok(flow.includes("by <b>desk</b>") && flow.includes("ensure ×2"), "task: agent and checks");
  assert.ok(flow.includes("<b>owner</b> decides"), "ask: role");
  assert.ok(flow.includes("&lt;Go?&gt;") && !flow.includes("<Go?>"), "text is escaped");
  assert.ok(flow.includes("n &gt; 1") && flow.includes(">else<"), "both branches, each labelled");
  // In a run, each step is coloured by its state, with its output.
  const run = JSON.parse(JSON.stringify(SAMPLE.workflows[0]));
  run.state = "waiting";
  Object.assign(run.steps[0], { state: "done", attempts: 2, output: "billing", ensures: [{ ensure: "a", passed: true, attempt: 2 }] });
  run.steps[1].state = "waiting";
  run.steps[1].children[0].state = "waiting";
  Object.assign(run.steps[1].children[0].children[0], { state: "waiting", asks: [{ id: "1.2", roles: ["owner"], message: "Go on?", choices: ["approve", "reject"] }] });
  run.steps[1].children[1].state = "skipped";
  const drawn = graph.draw({ mode: "run", workflow: run, run: { state: "waiting" } });
  assert.ok(/class="card k-task s-done"/.test(drawn), drawn);
  assert.ok(/class="card k-ask s-waiting"/.test(drawn), drawn);
  assert.ok(drawn.includes("Go on?") && drawn.includes("waiting on owner"));
  assert.ok(drawn.includes('<pre class="output">billing</pre>'));
  assert.ok(drawn.includes('class="arm s-skipped"'));
});

check("what goes on at the same time is drawn side by side, each way with its word", async () => {
  const { graph } = vscode.extensions.getExtension("nooticr.leashlang").exports;
  const step = (kind, name, children = [], more = {}) => ({ addr: "1", kind, name, file: "/p/main.leash", line: 1, children, ...more });
  const wait = (note) => step("wait", "wait", [], { note });
  const draw = (...steps) => graph.draw({ mode: "plan", workflow: step("workflow", "main", steps) });
  const labels = (html) => [...html.matchAll(/class="arm-label"[^>]*>([^<]*)</g)].map((m) => m[1]);
  const race = draw(step("race", "race, the first to end counts", [step("way", "way 1", [wait("1s")]), step("way", "or", [wait("2s")])]));
  assert.deepStrictEqual(labels(race), ["way 1", "or"]);
  assert.ok(race.includes("race, the first to end counts"), race);
  const both = draw(step("parallel", "parallel", [step("branch", "branch 1", [wait("1s")]), step("branch", "and", [wait("2s")])]));
  assert.deepStrictEqual(labels(both), ["branch 1", "and"]);
  assert.deepStrictEqual(labels(draw(step("parallel", "parallel", [wait("1s"), wait("2s")]))), []);
  const some = draw(step("for", "for r", [wait("1s")], { var: "r", parallel: 3, first: "2" }));
  assert.ok(some.includes("for each r, 3 at a time, the first 2"), some);
  const held = draw(step("hold", "hold desk", [wait("1s"), step("branch", "else", [wait("2s")])]));
  assert.ok(held.includes("1s") && held.includes("2s"), "the steps under a lock are drawn");
  assert.deepStrictEqual(labels(held), ["else"]);
});

check("Show Workflow draws the program's plan, and a click opens its line", async () => {
  await vscode.window.showTextDocument(doc);
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  await vscode.commands.executeCommand("leash.showWorkflow");
  const v = await until("the plan", () => {
    const w = ext.exports.views().workflow;
    return w && w.data && (w.data.plan || w.data.error) ? w : undefined;
  });
  assert.ok(!v.data.error, v.data.error);
  const wf = v.data.plan.workflows[0];
  assert.strictEqual(wf.name, "welcome");
  const draft = wf.steps.find((s) => s.kind === "task");
  assert.strictEqual(draft.name, "draft");
  assert.strictEqual(draft.ensure, 3);
  assert.strictEqual(draft.agent, "writer");
  assert.strictEqual(wf.steps.find((s) => s.kind === "ask").role, "owner");
  assert.ok(v.panel.webview.html.includes("Content-Security-Policy"));
  assert.ok(v.panel.webview.options.enableScripts);
  // What a click on the card sends: the file and line of the step.
  await ext.exports.reveal(draft.file, draft.line, v.cwd);
  const ed = vscode.window.activeTextEditor;
  assert.strictEqual(path.basename(ed.document.uri.fsPath), "main.leash");
  assert.strictEqual(ed.selection.active.line, draft.line - 1);
  // Saved with another step: the plan is read again.
  const before = v.data.plan.plan;
  const at = doc.getText().indexOf("  ensure note.exists");
  const ed2 = await vscode.window.showTextDocument(doc);
  await ed2.edit((e) => e.insert(doc.positionAt(at), '  say "sent"\n'));
  await doc.save();
  await until("the plan read again", () => v.data.plan && v.data.plan.plan !== before);
  assert.ok(v.data.plan.workflows[0].steps.some((s) => s.kind === "say"));
  await vscode.commands.executeCommand("undo");
  await doc.save();
  await until("the plan as it was", () => v.data.plan && v.data.plan.plan === before);
});

check("Show Run colours the plan by state, and follows the run as it goes", async () => {
  const ext = vscode.extensions.getExtension("nooticr.leashlang");
  const program = path.join(folder(), "review");
  const journal = path.join(program, "runs", "r.jsonl");
  const leash = (...args) => {
    try {
      return execFileSync("leash", args, { cwd: folder(), encoding: "utf8" });
    } catch (e) {
      return e.stdout; // waiting on a person: exit 2
    }
  };
  leash("run", program, "--journal", journal, "--view", "lines", "--as", "owner");
  await vscode.commands.executeCommand("leash.showRun", vscode.Uri.file(journal));
  const v = await until("the run", () => {
    const r = ext.exports.views().run;
    return r && r.data && (r.data.status || r.data.error) ? r : undefined;
  });
  assert.ok(!v.data.error, v.data.error);
  const g = v.data.status.graph;
  assert.strictEqual(g.state, "waiting");
  const ask = g.steps.find((s) => s.kind === "ask");
  assert.strictEqual(ask.state, "waiting");
  assert.strictEqual(ask.asks[0].message, "Ship it?");
  assert.strictEqual(g.steps.find((s) => s.kind === "say").state, "not played");
  // Answered and played on: the view follows the journal by itself.
  leash("answer", journal, "1.1", "approve", "--as", "owner");
  leash("run", program, "--journal", journal, "--view", "lines");
  await until("the run done", () => v.data.status && v.data.status.state === "done", 15000);
  const after = v.data.status.graph;
  assert.ok(after.steps.every((s) => s.state === "done"), JSON.stringify(after.steps.map((s) => s.state)));
  v.panel.dispose();
  ext.exports.views().workflow && ext.exports.views().workflow.panel.dispose();
});

check("a test is debugged: a breakpoint, its line, then to the end", async () => {
  const examples = path.resolve(__dirname, "../../../examples");
  const program = path.join(folder(), "welcome");
  require("fs").cpSync(path.join(examples, "welcome"), program, { recursive: true });
  const file = path.join(program, "main.leash");
  const wdoc = await vscode.workspace.openTextDocument(file);
  await vscode.window.showTextDocument(wdoc);
  // "Debug this test" stands above the test.
  const lenses = await until("the code lens", async () => {
    const l = await vscode.commands.executeCommand("vscode.executeCodeLensProvider", wdoc.uri);
    return l && l.find((x) => x.command && x.command.command === "leash.debugTest") ? l : undefined;
  });
  const lens = lenses.find((x) => x.command && x.command.command === "leash.debugTest");
  assert.strictEqual(lens.range.start.line + 1, wdoc.getText().split("\n").findIndex((l) => l.startsWith("test ")) + 1);
  const name = lens.command.arguments[1];
  assert.strictEqual(name, "a note that is too long is refused, then accepted");
  // The task's line, as the editor's margin sets it.
  const taskLine = wdoc.getText().split("\n").findIndex((l) => l.includes("= task draft"));
  const bp = new vscode.SourceBreakpoint(new vscode.Location(wdoc.uri, new vscode.Position(taskLine, 0)));
  vscode.debug.addBreakpoints([bp]);
  // What goes between VS Code and `leash dap`, as a tracker sees it.
  const seen = [];
  const tracker = vscode.debug.registerDebugAdapterTrackerFactory("leash", {
    createDebugAdapterTracker: () => ({ onDidSendMessage: (m) => seen.push(m) }),
  });
  let ended = false;
  const done = vscode.debug.onDidTerminateDebugSession((s) => {
    if (s.type === "leash") ended = true;
  });
  try {
    const started = await vscode.commands.executeCommand("leash.debugTest", wdoc.uri, name);
    assert.ok(started, "the debug session started");
    const stopped = await until("the stop at the breakpoint", () =>
      seen.find((m) => m.type === "event" && m.event === "stopped")
    );
    assert.strictEqual(stopped.body.reason, "breakpoint");
    const session = vscode.debug.activeDebugSession;
    assert.strictEqual(session.type, "leash");
    const trace = await session.customRequest("stackTrace", { threadId: stopped.body.threadId });
    const top = trace.stackFrames[0];
    console.log("    stopped at", top.name, "line", top.line);
    assert.strictEqual(top.name, "task draft");
    assert.strictEqual(top.line, taskLine + 1);
    assert.strictEqual(path.basename(top.source.path), "main.leash");
    const vars = await session.customRequest("variables", { variablesReference: 1 });
    assert.ok(vars.variables.some((v) => v.name === "name" && v.value === '"Ana"'), JSON.stringify(vars));
    const said = await session.customRequest("evaluate", { expression: "company.len", context: "repl" });
    assert.strictEqual(said.result, "12");
    await session.customRequest("continue", { threadId: stopped.body.threadId });
    const exited = await until("the run's end", () => seen.find((m) => m.type === "event" && m.event === "exited"));
    assert.strictEqual(exited.body.exitCode, 0);
    const out = seen
      .filter((m) => m.type === "event" && m.event === "output")
      .map((m) => m.body.output)
      .join("");
    assert.ok(/passed/.test(out), out);
    await until("the session's end", () => ended, 15000);
  } finally {
    vscode.debug.removeBreakpoints([bp]);
    tracker.dispose();
    done.dispose();
  }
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
