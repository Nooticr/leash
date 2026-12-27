// One page for the six examples. It keeps the messages and the state, draws what the agent sends,
// and does what the agent asks of it: a colour, a choice among steps, a yes or a no.
const $ = id => document.getElementById(id);
const doors = ["agentic_chat", "agentic_generative_ui", "human_in_the_loop", "predictive_state_updates", "shared_state", "tool_based_generative_ui"];
for (const d of doors) $("which").append(new Option(d, d));
let messages = [], state = {};
const line = (kind, text) => { const p = document.createElement("p"); p.className = kind; p.textContent = text; $("log").append(p); return p; };
const draw = () => $("state").textContent = JSON.stringify(state, null, 1);
$("which").onchange = () => { messages = []; state = {}; $("log").textContent = ""; draw(); };

const button = (at, text, then) => { const b = document.createElement("button"); b.textContent = text; b.onclick = () => { at.remove(); then(); }; at.append(b); };
// What the agent asks of the page, by the name of the question.
const tools = {
  background(show, answer) { document.body.style.background = show.background; answer(true); },
  steps(show, answer) {
    const box = line("ask", "");
    const ticks = show.map(s => { const l = document.createElement("label"), c = document.createElement("input"); c.type = "checkbox"; c.checked = true; l.append(c, s.description); box.append(l); return c; });
    button(box, "Accept", () => answer({ accepted: true, steps: show.map((s, i) => ({ description: s.description, enabled: ticks[i].checked })) }));
    button(box, "Refuse", () => answer({ accepted: false }));
  },
  document(show, answer) { this.haiku(show, answer); },
  haiku(show, answer) { const box = line("ask", typeof show == "string" ? show : [...show.japanese, ...show.english].join(" / ")); button(box, "Accept", () => answer(true)); button(box, "Refuse", () => answer(false)); },
};
function changed(e) {
  if (e.type == "STATE_SNAPSHOT") state = e.snapshot;
  if (e.type == "STATE_DELTA") for (const op of e.delta) { const way = op.path.split("/").slice(1), last = way.pop(); way.reduce((o, k) => o[k], state)[last] = op.value; }
  draw();
}

$("say").onsubmit = async ev => {
  ev.preventDefault();
  const door = "/" + $("which").value, content = $("q").value; $("q").value = "";
  messages.push({ role: "user", content }); line("user", content);
  const inputs = { messages };
  if (door == "/shared_state") inputs.recipe = state.recipe ?? {};
  if (door == "/predictive_state_updates") inputs.document = state.document ?? "";
  const r = await fetch(door, { method: "POST", headers: { accept: "text/event-stream" }, body: JSON.stringify({ inputs }) });
  if (!r.ok) return line("error", (await r.json()).error);
  const read = r.body.pipeThrough(new TextDecoderStream()).getReader(); let rest = "", run, bubble;
  for (let p; !(p = await read.read()).done; ) {
    const parts = (rest + p.value).split("\n\n"); rest = parts.pop();
    for (const part of parts) {
      const data = /^data: (.*)$/m.exec(part); if (!data) continue;
      const e = JSON.parse(data[1]);
      if (e.type == "started") run = e.run;
      if (e.type == "said") changed(JSON.parse(e.text));
      if (e.type == "ask") tools[e.message](e.context.show, value => fetch(`${door}/runs/${run}/answers`, { method: "POST", body: JSON.stringify({ ask: e.ask, n: e.asking, answer: "provide", value }) }));
      if (e.type == "token" && e.step == "write") { if (e.begins) state = { document: "" }; state.document += e.text; draw(); }
      else if (e.type == "token") { if (e.begins || !bubble) bubble = line("assistant", ""); bubble.textContent += e.text; }
      if (e.type == "done") { if (e.result) { (bubble ??= line("assistant", "")).textContent = e.result; messages.push({ role: "assistant", content: e.result }); } }
      if (e.type == "failed") line("error", e.error);
    }
  }
};
