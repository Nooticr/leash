// The workflow view: a program's plan (`leash plan --format json`), or a
// run drawn on it (`leash status --format json`), as a vertical flow of
// steps. Nothing here needs VS Code: `page` writes the webview's HTML and
// `draw` turns the JSON into the flow's markup, in the webview and in the
// tests alike.
//
// `draw` and `client` run inside the webview, where they are sent as their
// source text: they use nothing from outside their own body.

/* eslint-disable no-inner-declarations */

// The flow of one workflow, as HTML. `model` is
// `{ mode: "plan" | "run", workflow: <node>, run?: <status JSON> }`; a node
// has `addr`, `name`, `kind`, `file`, `line`, the fields of its kind, its
// `children` (or `steps`, for a workflow at the root) and, in a run, its
// `state`. Every text is escaped: the markup holds no script and no style.
function draw(model) {
  const esc = (s) =>
    String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const ICONS = {
    task: '<path d="M8 1.5l1.6 3.6 3.9.4-2.9 2.6.8 3.9L8 10l-3.4 2 .8-3.9L2.5 5.5l3.9-.4z"/>',
    ask: '<circle cx="8" cy="5.5" r="2.5"/><path d="M3 14c.6-3 2.6-4.5 5-4.5s4.4 1.5 5 4.5"/>',
    call: '<path d="M9.5 2.5l-3 11M4.5 5L1.5 8l3 3M11.5 5l3 3-3 3"/>',
    workflow: '<rect x="1.5" y="2" width="5" height="4" rx="1"/><rect x="9.5" y="10" width="5" height="4" rx="1"/><path d="M4 6v4.5c0 .8.7 1.5 1.5 1.5h4"/>',
    run: '<path d="M4 2.5v11l9-5.5z"/>',
    spawn: '<path d="M2 8h8M7 5l3 3-3 3M12.5 3v10"/>',
    if: '<path d="M8 1.5v5M8 6.5L3.5 11v3M8 6.5l4.5 4.5v3"/>',
    "match arm": '<path d="M8 1.5v5M8 6.5L3.5 11v3M8 6.5l4.5 4.5v3"/>',
    branch: '<circle cx="8" cy="8" r="2"/>',
    for: '<path d="M3 6a5 5 0 0 1 9-1.5M13 10a5 5 0 0 1-9 1.5"/><path d="M12.5 1.5v3h-3M3.5 14.5v-3h3"/>',
    repeat: '<path d="M3 6a5 5 0 0 1 9-1.5M13 10a5 5 0 0 1-9 1.5"/><path d="M12.5 1.5v3h-3M3.5 14.5v-3h3"/>',
    follow: '<circle cx="8" cy="8" r="5.5"/><path d="M8 4.5V8l2.5 1.5"/>',
    watch: '<path d="M1.5 8s2.5-4.5 6.5-4.5S14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z"/><circle cx="8" cy="8" r="2"/>',
    parallel: '<path d="M4 2v12M8 2v12M12 2v12"/>',
    start: '<path d="M4 2v12M12 2v12M4 8h8"/>',
    race: '<path d="M4 14V2.5M4 3h8.5l-2 3 2 3H4"/>',
    listen: '<path d="M3 9.5a5 5 0 0 1 10 0M5.5 9.5a2.5 2.5 0 0 1 5 0"/><circle cx="8" cy="11.5" r="1.2"/>',
    stages: '<circle cx="4" cy="4" r="2"/><circle cx="12" cy="12" r="2"/><path d="M6 4h4.5a1.5 1.5 0 0 1 1.5 1.5V10M10 12H5.5a1.5 1.5 0 0 1-1.5-1.5V6"/>',
    go: '<path d="M3 3v5.5h9M9 5.5l3 3-3 3"/>',
    together: '<rect x="2.5" y="2.5" width="11" height="11" rx="2"/><path d="M5.5 8.2l1.8 1.8 3.4-3.8"/>',
    hold: '<rect x="3" y="7" width="10" height="7" rx="1"/><path d="M5 7V5a3 3 0 0 1 6 0v2"/>',
    now: '<circle cx="8" cy="8" r="5.5"/><path d="M8 4.5V8l2.5 1.5"/>',
    say: '<path d="M2 3h12v7H6l-3 3v-3H2z"/>',
    notify: '<path d="M8 2a4 4 0 0 0-4 4v3l-1.5 2.5h11L12 9V6a4 4 0 0 0-4-4zM6.5 13.5a1.5 1.5 0 0 0 3 0"/>',
    wait: '<path d="M4 1.5h8M4 14.5h8M5 1.5c0 4 6 4 6 6.5S5 10.5 5 14.5M11 1.5c0 2-1 3-3 4"/>',
    emit: '<path d="M2 6v4h3l5 3V3L5 6zM12.5 5.5a3.5 3.5 0 0 1 0 5"/>',
    keep: '<path d="M3.5 1.5h9v13L8 11l-4.5 3.5z"/>',
    post: '<path d="M2 14V9M6 14V5M10 14V7M14 14V2"/>',
    break: '<path d="M3 3l10 10M13 3L3 13"/>',
    continue: '<path d="M3 8h9M9 5l3 3-3 3"/>',
  };
  const icon = (kind) =>
    `<svg class="icon" viewBox="0 0 16 16" aria-hidden="true">${ICONS[kind] || ICONS.branch}</svg>`;
  const STATES = {
    done: "done",
    running: "running",
    waiting: "waiting",
    failed: "failed",
    cancelled: "cancelled",
    skipped: "skipped",
    "not played": "idle",
  };
  const run = model.mode === "run";
  const stateOf = (n) => (run ? STATES[n.state] || "idle" : "plan");
  const kidsOf = (n) => n.children || n.steps || [];
  const where = (n) => (n.file ? ` data-file="${esc(n.file)}" data-line="${esc(n.line || 1)}"` : "");
  const short = (s, max) => {
    const t = String(s == null ? "" : s);
    return t.length > max ? t.slice(0, max) + "…" : t;
  };
  const chips = (list) => list.filter(Boolean).map((c) => `<span class="chip">${c}</span>`).join("");

  // What a step's card says under its name: who does it, what it checks,
  // what it asks; in a run, how it went.
  function meta(n) {
    const out = [];
    if (n.kind === "task") {
      if (n.agent) out.push(`by <b>${esc(n.agent)}</b>`);
      out.push(`ensure ×${esc(n.ensure || 0)}`);
      if (n.tools && n.tools.length) out.push(`tools: ${esc(n.tools.join(", "))}`);
      if (n.type) out.push(`→ ${esc(n.out || "")}: ${esc(n.type)}`);
    } else if (n.kind === "ask") {
      out.push(`<b>${esc(n.role)}</b> decides`);
      if (n.type) out.push(esc(n.type));
    } else if (n.kind === "call") {
      out.push(`tool <b>${esc(n.tool)}</b>`);
    } else if (n.kind === "workflow" || n.kind === "run") {
      if (n.agents && n.agents.length) out.push(`agents: ${esc(n.agents.join(", "))}`);
    } else if (n.note) {
      out.push(esc(n.note));
    }
    if (run) {
      if (n.attempts > 1) out.push(`${esc(n.attempts)} attempts`);
      if (n.model) out.push(esc(n.model));
      if (n.input_tokens || n.output_tokens)
        out.push(`${esc(n.input_tokens || 0)} in / ${esc(n.output_tokens || 0)} out`);
      if (n.ms) out.push(`${(n.ms / 1000).toFixed(1)}s`);
      if (n.instances > 1) out.push(`×${esc(n.instances)}`);
    }
    return out.length ? `<div class="meta">${chips(out)}</div>` : "";
  }

  // In a run: the checks, the output, the question open, the failure.
  function played(n) {
    if (!run) return "";
    let out = "";
    const last = (n.ensures || []).filter((e) => e.attempt == null || e.attempt === n.attempts);
    if (last.length && n.kind === "task") {
      out += `<div class="checks">${last
        .map(
          (e) =>
            `<span class="check ${e.passed ? "pass" : "fail"}" title="${esc(e.why || e.ensure)}">${
              e.passed ? "✓" : "✗"
            } ${esc(short(e.ensure, 60))}</span>`
        )
        .join("")}</div>`;
    }
    for (const q of n.asks || []) {
      const choices = (q.choices || []).map(esc).join(" · ");
      const said = q.message && q.message !== n.label ? `<span>${esc(q.message)}</span>` : "";
      out += `<div class="question"><span class="label">waiting on ${esc((q.roles || []).join(", "))}</span>${said}${
        choices ? `<span class="choices">answer: ${choices}</span>` : ""
      }</div>`;
    }
    if (n.failure && (n.state === "failed" || n.retrying)) {
      const kind = n.failure.kind && n.failure.kind !== "other" ? `[${esc(n.failure.kind)}] ` : "";
      out += `<div class="reason">${kind}${esc(short(n.failure.reason, 400))}</div>`;
    }
    if (n.output != null && n.output !== "" && n.kind !== "workflow") {
      out += `<pre class="output">${esc(n.output)}</pre>`;
    }
    return out;
  }

  function card(n) {
    const name = n.label && n.kind !== "ask" ? n.label : n.name;
    const sub = n.kind === "ask" && n.label ? `<div class="sub">${esc(n.label)}</div>` : "";
    const state = stateOf(n);
    const badge = run ? `<span class="badge">${esc(n.state || "not played")}</span>` : "";
    return `<div class="card k-${esc(n.kind.replace(" ", "-"))} s-${state}"${where(n)} tabindex="0" title="${esc(
      n.file ? `${n.file}:${n.line}` : n.addr
    )}">
<div class="head">${icon(n.kind)}<span class="name">${esc(name)}</span><span class="kind">${esc(n.kind)}</span>${badge}<span class="addr">${esc(n.addr)}</span></div>${sub}${meta(n)}${played(n)}</div>`;
  }

  function flow(list) {
    return `<div class="flow">${list.map(step).join("")}</div>`;
  }

  function step(n) {
    const state = stateOf(n);
    const kids = kidsOf(n);
    switch (n.kind) {
      case "if": {
        const head = `<div class="fork-head s-${state}"${where(n)} tabindex="0">${icon("if")}<span class="name">if</span><code>${esc(
          n.condition
        )}</code></div>`;
        const arms = kids
          .map(
            (b, i) =>
              `<div class="arm s-${stateOf(b)}"><div class="arm-label"${where(b)}>${
                i === 0 ? "then" : "else"
              }</div>${kidsOf(b).length ? flow(kidsOf(b)) : '<div class="empty">nothing</div>'}</div>`
          )
          .join("");
        return `<div class="node fork">${head}<div class="arms">${arms}</div></div>`;
      }
      case "match arm": {
        // A `match` is read as a chain of `if`s, each arm in the else of
        // the one before: drawn as one match, an arm a row.
        const arms = [];
        let cur = n;
        for (;;) {
          const [then, other] = kidsOf(cur);
          arms.push({ label: cur.condition, node: then });
          const next = other && kidsOf(other).length === 1 && kidsOf(other)[0].kind === "match arm";
          if (next) {
            cur = kidsOf(other)[0];
            continue;
          }
          if (other) arms.push({ label: cur.last_arm || "_", node: other });
          break;
        }
        // `x is A`, `x is B`: the subject once, at the top.
        const first = String(arms[0].label || "");
        const cut = first.indexOf(" is ");
        const subject = cut > 0 ? first.slice(0, cut) : "";
        const shared = subject && arms.every((a) => String(a.label || "").startsWith(subject + " is "));
        const label = (a) => (shared ? String(a.label).slice(subject.length + 4) : a.label);
        const head = `<div class="fork-head s-${state}"${where(n)} tabindex="0">${icon("match arm")}<span class="name">match</span>${
          shared ? `<code>${esc(subject)}</code>` : ""
        }</div>`;
        const rows = arms
          .map(
            (a) =>
              `<div class="case s-${stateOf(a.node)}"><div class="case-label"${where(a.node)}><code>${esc(label(a))}</code></div><div class="case-body">${
                kidsOf(a.node).length ? flow(kidsOf(a.node)) : '<div class="empty">no step</div>'
              }</div></div>`
          )
          .join("");
        return `<div class="node fork">${head}<div class="cases">${rows}</div></div>`;
      }
      case "branch":
        return flow(kids);
      case "way":
      case "stage":
        return flow(kids);
      case "race":
      case "listen":
      case "stages":
      case "parallel":
      case "start": {
        // The ways of a race have `or` between them; the others all end.
        const head = `<div class="group-head"${where(n)}>${icon(n.kind)}<span class="name">${esc(n.name)}</span></div>`;
        const label = (k) =>
          k.kind === "way" || k.kind === "branch" || k.kind === "stage"
            ? `<div class="arm-label"${where(k)}>${esc(k.name)}</div>`
            : "";
        return `<div class="node group side s-${state}">${head}<div class="arms">${kids
          .map((k) => `<div class="arm${k.kind === "way" ? ` s-${stateOf(k)}` : ""}">${label(k)}${flow([k])}</div>`)
          .join("")}</div></div>`;
      }
      case "for":
      case "repeat":
      case "hold":
      case "together":
      case "follow":
      case "workflow":
      case "run": {
        const loop = n.kind === "for" || n.kind === "repeat";
        const title =
          n.kind === "for"
            ? `for each ${n.var}${n.parallel ? `, ${n.parallel} at a time` : ""}${n.first ? `, the first ${n.first}` : ""}`
            : n.kind === "follow"
            ? `follow: ${n.note || ""}`
            : n.name;
        const top = loop ? `<div class="group-head"${where(n)}>${icon(n.kind)}<span class="name">${esc(title)}</span></div>` : card(n);
        // A `hold` may say what is played when its locks cannot be had.
        const held = kids.filter((k) => n.kind !== "hold" || k.kind !== "branch");
        const without = kids
          .filter((k) => !held.includes(k))
          .map((k) => `<div class="arm s-${stateOf(k)}"><div class="arm-label"${where(k)}>${esc(k.name)}</div>${flow(kidsOf(k))}</div>`)
          .join("");
        return `<div class="node group ${loop ? "loop" : "nested"} s-${state}">${top}${held.length ? flow(held) : ""}${without}</div>`;
      }
      default:
        return `<div class="node">${card(n)}</div>`;
    }
  }

  const w = model.workflow;
  if (!w) return '<div class="empty">No workflow.</div>';
  return flow(kidsOf(w));
}

// What runs in the webview: draws what the extension sends, and sends back
// the file and line of a step clicked.
function client(draw, first) {
  const vscode = acquireVsCodeApi();
  const root = document.getElementById("flow");
  const header = document.getElementById("header");
  const picker = document.getElementById("workflows");
  let data = first || vscode.getState() || null;
  let chosen = (data && data.chosen) || null;
  const esc = (s) =>
    String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

  function render() {
    if (!data) return;
    if (data.error) {
      header.innerHTML = `<span class="title">${esc(data.title || "Leash")}</span>`;
      picker.hidden = true;
      root.innerHTML = `<div class="error">${esc(data.error)}</div>`;
      return;
    }
    if (data.mode === "run") {
      const s = data.status || {};
      const c = s.cost || {};
      const facts = [
        `<span class="badge s-${esc(s.state)}">${esc(s.state)}</span>`,
        `${esc(s.events)} event(s)`,
        c.model_turns ? `${esc(c.model_turns)} model turn(s), ${esc(c.input_tokens)} in / ${esc(c.output_tokens)} out` : "",
        s.reason ? `<span class="why">${esc(s.reason)}</span>` : "",
      ].filter(Boolean);
      header.innerHTML = `<span class="title">${esc(data.title)}</span><span class="facts">${facts.join(
        '<span class="dot">·</span>'
      )}</span>`;
      picker.hidden = true;
      root.innerHTML = s.graph
        ? draw({ mode: "run", workflow: s.graph, run: s })
        : '<div class="empty">The run has no plan to draw yet.</div>';
    } else {
      const all = (data.plan && data.plan.workflows) || [];
      if (!all.some((w) => w.name === chosen)) chosen = all.length ? all[0].name : null;
      picker.hidden = all.length < 2;
      picker.innerHTML = all
        .map((w) => `<option value="${esc(w.name)}"${w.name === chosen ? " selected" : ""}>${esc(w.name)}</option>`)
        .join("");
      const plan = data.plan ? String(data.plan.plan || "").slice(0, 12) : "";
      header.innerHTML = `<span class="title">${esc(data.title)}</span><span class="facts">plan ${esc(plan)}</span>`;
      root.innerHTML = draw({ mode: "plan", workflow: all.find((w) => w.name === chosen) });
    }
    vscode.setState(Object.assign({}, data, { chosen }));
  }

  picker.addEventListener("change", () => {
    chosen = picker.value;
    render();
  });
  const reveal = (e) => {
    const el = e.target.closest("[data-file]");
    if (el) vscode.postMessage({ type: "reveal", file: el.dataset.file, line: Number(el.dataset.line) });
  };
  root.addEventListener("click", reveal);
  root.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") reveal(e);
  });
  window.addEventListener("message", (e) => {
    if (e.data && e.data.type === "data") {
      data = e.data.data;
      render();
    }
  });
  render();
  vscode.postMessage({ type: "ready" });
}

const STYLE = `
:root { --done: var(--vscode-testing-iconPassed, #73c991); --running: var(--vscode-charts-blue, #3794ff);
  --waiting: var(--vscode-charts-yellow, #cca700); --failed: var(--vscode-testing-iconFailed, #f14c4c);
  --idle: var(--vscode-disabledForeground, #888); --line: var(--vscode-editorWidget-border, var(--vscode-panel-border, #4446)); }
body { font-family: var(--vscode-font-family); font-size: var(--vscode-font-size); color: var(--vscode-foreground);
  background: var(--vscode-editor-background); margin: 0; padding: 0 20px 40px; }
#bar { position: sticky; top: 0; z-index: 2; display: flex; align-items: center; gap: 12px; padding: 12px 0 10px;
  background: var(--vscode-editor-background); border-bottom: 1px solid var(--line); margin-bottom: 18px; }
#header { display: flex; align-items: baseline; gap: 12px; flex-wrap: wrap; flex: 1; }
.title { font-weight: 600; font-size: 1.15em; }
.facts { color: var(--vscode-descriptionForeground); display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
.dot { opacity: .5; }
.why { color: var(--failed); }
select { background: var(--vscode-dropdown-background); color: var(--vscode-dropdown-foreground);
  border: 1px solid var(--vscode-dropdown-border, var(--line)); padding: 3px 6px; border-radius: 3px; font: inherit; }
.flow { display: flex; flex-direction: column; align-items: stretch; position: relative; }
.flow > .node, .flow > .flow { position: relative; padding-top: 14px; }
.flow > .node:first-child, .flow > .flow:first-child { padding-top: 0; }
.flow > .node + .node::before { content: ""; position: absolute; left: 22px; top: 0; height: 14px; border-left: 2px solid var(--line); }
.card { border: 1px solid var(--line); border-left: 4px solid var(--idle); border-radius: 6px; padding: 8px 12px 9px;
  background: var(--vscode-editorWidget-background, var(--vscode-sideBar-background)); cursor: pointer; max-width: 720px;
  transition: border-color .15s, box-shadow .15s; }
.card:hover, .card:focus { outline: none; border-color: var(--vscode-focusBorder); box-shadow: 0 0 0 1px var(--vscode-focusBorder); }
.card.s-plan { border-left-color: var(--vscode-textLink-foreground, #3794ff); }
.card.s-plan.k-ask { border-left-color: var(--waiting); }
.card.s-plan.k-call { border-left-color: var(--vscode-charts-purple, #b180d7); }
.head { display: flex; align-items: center; gap: 8px; }
.icon { width: 16px; height: 16px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: round; stroke-linejoin: round; opacity: .9; }
.name { font-weight: 600; }
.kind { font-size: .82em; text-transform: uppercase; letter-spacing: .05em; color: var(--vscode-descriptionForeground); }
.addr { margin-left: auto; font-family: var(--vscode-editor-font-family); font-size: .85em; color: var(--vscode-descriptionForeground); }
.sub { margin-top: 3px; color: var(--vscode-foreground); opacity: .85; }
.meta { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 6px; }
.chip { font-size: .85em; padding: 1px 7px; border-radius: 10px; background: var(--vscode-badge-background); color: var(--vscode-badge-foreground); opacity: .9; }
.chip b { font-weight: 600; }
.badge { font-size: .78em; padding: 1px 7px; border-radius: 10px; border: 1px solid currentColor; text-transform: lowercase; }
.s-done .badge, .badge.s-done { color: var(--done); }
.s-running .badge, .badge.s-running { color: var(--running); }
.s-waiting .badge, .badge.s-waiting { color: var(--waiting); }
.s-failed .badge, .badge.s-failed, .badge.s-cancelled { color: var(--failed); }
.s-idle .badge, .s-skipped .badge { color: var(--idle); }
.card.s-done { border-left-color: var(--done); }
.card.s-running { border-left-color: var(--running); box-shadow: 0 0 0 1px color-mix(in srgb, var(--running) 40%, transparent); }
.card.s-waiting { border-left-color: var(--waiting); background: color-mix(in srgb, var(--waiting) 8%, var(--vscode-editorWidget-background, transparent)); }
.card.s-failed, .card.s-cancelled { border-left-color: var(--failed); background: color-mix(in srgb, var(--failed) 8%, var(--vscode-editorWidget-background, transparent)); }
.card.s-idle { opacity: .6; }
.card.s-skipped { opacity: .45; border-style: dashed; }
.checks { display: flex; flex-wrap: wrap; gap: 4px 10px; margin-top: 6px; font-family: var(--vscode-editor-font-family); font-size: .85em; }
.check.pass { color: var(--done); } .check.fail { color: var(--failed); }
.question { margin-top: 8px; padding: 6px 9px; border-radius: 4px; border: 1px solid var(--waiting); display: flex; flex-direction: column; gap: 3px; }
.question .label { font-size: .8em; text-transform: uppercase; letter-spacing: .05em; color: var(--waiting); }
.question .choices { color: var(--vscode-descriptionForeground); font-size: .9em; }
.reason { margin-top: 8px; color: var(--failed); white-space: pre-wrap; }
.output { margin: 8px 0 0; padding: 6px 9px; max-height: 9em; overflow: auto; white-space: pre-wrap; word-break: break-word;
  font-family: var(--vscode-editor-font-family); font-size: .88em; background: var(--vscode-textCodeBlock-background, #8881); border-radius: 4px; }
.fork-head, .group-head { display: inline-flex; align-items: center; gap: 8px; padding: 4px 10px; border-radius: 14px; cursor: pointer;
  border: 1px solid var(--line); background: var(--vscode-editorWidget-background, transparent); max-width: 720px; }
.fork-head code { font-family: var(--vscode-editor-font-family); font-size: .9em; color: var(--vscode-textPreformat-foreground, inherit); white-space: pre-wrap; }
.fork-head.s-idle, .fork-head.s-skipped { opacity: .6; }
.arms { display: flex; flex-wrap: wrap; gap: 14px; margin-top: 10px; align-items: flex-start; }
.arm { flex: 1 1 0; min-width: 220px; border-left: 2px solid var(--line); padding-left: 12px; }
.arm.s-skipped { opacity: .55; border-left-style: dashed; }
.arm.s-done, .arm.s-running, .arm.s-waiting { border-left-color: var(--vscode-focusBorder); }
.cases { display: flex; flex-direction: column; gap: 8px; margin-top: 10px; }
.case { display: grid; grid-template-columns: minmax(120px, 28%) 1fr; gap: 12px; align-items: start;
  border-left: 2px solid var(--line); padding-left: 12px; }
.case.s-skipped { opacity: .55; border-left-style: dashed; }
.case.s-done, .case.s-running, .case.s-waiting { border-left-color: var(--vscode-focusBorder); }
.case-label { cursor: pointer; padding-top: 3px; }
.case-label code { font-family: var(--vscode-editor-font-family); font-size: .88em; color: var(--vscode-textPreformat-foreground, inherit); word-break: break-word; }
.case-body .empty { padding-top: 3px; }
.arm-label { font-size: .8em; text-transform: uppercase; letter-spacing: .05em; color: var(--vscode-descriptionForeground); margin-bottom: 8px; cursor: pointer; }
.group { border: 1px dashed var(--line); border-radius: 8px; padding: 10px 12px 12px; }
.group > .flow { margin-top: 10px; }
.group.nested { border-style: solid; }
.group.nested > .node, .group.nested > .card { margin-bottom: 0; }
.empty { color: var(--vscode-descriptionForeground); font-style: italic; }
.error { color: var(--failed); white-space: pre-wrap; font-family: var(--vscode-editor-font-family); padding: 12px;
  border: 1px solid var(--failed); border-radius: 6px; }
`;

// The webview's whole page. `cspSource` is the webview's own origin;
// `nonce` lets in the one script and the one style sheet, and nothing else
// runs or loads: no network, no inline handler.
function page({ cspSource, nonce, title, data }) {
  const csp = [
    "default-src 'none'",
    `style-src ${cspSource} 'nonce-${nonce}'`,
    `script-src 'nonce-${nonce}'`,
    `img-src ${cspSource} data:`,
    `font-src ${cspSource}`,
  ].join("; ");
  const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  // The first data goes in as the page's state, to draw before any message.
  const first = JSON.stringify(data || null).replace(/</g, "\\u003c");
  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="${csp}">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>${esc(title || "Leash")}</title>
<style nonce="${nonce}">${STYLE}</style>
</head>
<body>
<div id="bar"><div id="header"></div><select id="workflows" hidden aria-label="Workflow"></select></div>
<div id="flow"></div>
<script nonce="${nonce}">
const FIRST = ${first};
const draw = (${draw.toString()});
(${client.toString()})(draw, FIRST);
</script>
</body>
</html>`;
}

function nonce() {
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
  let s = "";
  for (let i = 0; i < 32; i++) s += chars[Math.floor(Math.random() * chars.length)];
  return s;
}

module.exports = { draw, page, nonce };
