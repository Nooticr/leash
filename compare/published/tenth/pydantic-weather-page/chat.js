// What was said is held by the page alone: closed, it is gone.
let turns = [];                       // { user, assistant, calls, tools }
const chat = document.getElementById("chat"), box = document.getElementById("prompt");
const el = (cls, text) => { const d = document.createElement("div"); d.className = cls; d.textContent = text; return d; };

function draw() {
  chat.replaceChildren();
  turns.forEach((t, i) => {
    const mine = el("user", t.user);
    const undo = document.createElement("button"); undo.textContent = "Undo"; undo.className = "undo";
    undo.onclick = () => { box.value = turns[i].user; turns = turns.slice(0, i); draw(); };
    const retry = document.createElement("button"); retry.textContent = "Retry"; retry.className = "retry";
    retry.onclick = () => { const q = turns[i].user; turns = turns.slice(0, i); ask(q); };
    mine.append(undo, retry); chat.append(mine);
    for (const c of t.tools) {
      let text = `🛠️ Using ${c.title}\nParameters: ${JSON.stringify(c.parameters)}`;
      if (c.output) text += `\nOutput: ${JSON.stringify(c.output)}`;
      chat.append(el("tool", text));
    }
    if (t.assistant) {
      const face = document.createElement("img"); face.src = "https://pydantic.dev/docs/ai/img/logo-white.svg"; face.width = 24; face.alt = "";
      const said = el("bot", t.assistant); said.prepend(face); chat.append(said);
    }
    if (t.error) chat.append(el("error", t.error));
  });
}

async function ask(question) {
  const before = turns.filter(t => t.assistant && !t.error).map(({ user, assistant, calls }) => ({ user, assistant, calls }));
  const t = { user: question, assistant: "", calls: "", tools: [] };
  turns.push(t); box.value = ""; box.disabled = true; draw();
  try {
    const r = await fetch("/api/chat", { method: "POST", headers: { accept: "text/event-stream", "content-type": "application/json" }, body: JSON.stringify({ question, before }) });
    const words = r.body.pipeThrough(new TextDecoderStream()).getReader();
    let held = "";
    for (let p; !(p = await words.read()).done;) {
      held += p.value;
      for (let end; (end = held.indexOf("\n\n")) >= 0;) {
        const block = held.slice(0, end); held = held.slice(end + 2);
        const name = /^event: (.*)$/m.exec(block)?.[1], data = /^data: (.*)$/m.exec(block)?.[1];
        if (name && data) hear(t, name, JSON.parse(data));
      }
      draw();
    }
  } catch (e) { t.error = String(e); }
  box.disabled = false; draw();
}

function hear(t, name, d) {
  // A service that failed ends the run: what the model says meanwhile is not shown.
  if (name === "token" && t.tools.every(c => c.output)) t.assistant = (d.begins ? "" : t.assistant) + d.text;
  if (name === "taken_back") t.assistant = "";
  const v = d.value ?? d;
  if (name === "tool_call") t.tools.push(v);
  if (name === "tool_return") { const c = t.tools.find(c => c.id === v.id); if (c) c.output = v.output; }
  if (name === "done") { t.assistant = d.result.answer; t.calls = d.result.calls; }
  if (name === "failed" || name === "error") { t.assistant = ""; t.error = d.reason ?? d.error ?? "it failed"; }
}

document.getElementById("ask").onsubmit = e => { e.preventDefault(); if (box.value) ask(box.value); };
for (const b of document.querySelectorAll(".example")) b.onclick = () => { box.value = b.textContent; };
