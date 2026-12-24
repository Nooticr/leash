// The page keeps the transcript; the server keeps none of it.
const $ = id => document.getElementById(id);
const sessionId = crypto.randomUUID(), messages = [];
const line = (kind, text) => { const p = document.createElement("p"); p.className = kind; p.textContent = text; $("log").append(p); return p; };

async function follow(run) {
  let last = "0", over = false; const bubbles = {};
  while (!over) {
    try {
      const r = await fetch(`/api/chat/runs/${run}/events`, { headers: { "Last-Event-ID": last } });
      const read = r.body.pipeThrough(new TextDecoderStream()).getReader(); let rest = "";
      for (let p; !(p = await read.read()).done; ) {
        const parts = (rest + p.value).split("\n\n"); rest = parts.pop();
        for (const part of parts) {
          const id = /^id: (.*)$/m.exec(part), data = /^data: (.*)$/m.exec(part);
          if (id) last = id[1];
          if (!data) continue;
          const e = JSON.parse(data[1]), at = `${e.turn}`;
          if (e.type == "token") {
            const b = bubbles[at] ??= line("assistant", "");
            if (e.begins) b.textContent = "";
            b.textContent += e.text;
          }
          if (e.type == "said") { const s = JSON.parse(e.text); line("tool", `${s.type} ${s.name ?? ""} ${JSON.stringify(s.input ?? s.output ?? "")}`); }
          if (e.type == "done") { over = true; const b = Object.values(bubbles).pop() ?? line("assistant", ""); b.textContent = e.result; messages.push({ role: "assistant", content: e.result }); }
          if (e.type == "failed" || e.type == "cancelled") { over = true; line("error", e.error ?? "stopped"); }
        }
      }
    } catch (e) { await new Promise(r => setTimeout(r, 500)); }
  }
}

$("ask").onsubmit = async ev => {
  ev.preventDefault();
  const content = $("q").value; $("q").value = "";
  messages.push({ role: "user", content }); line("user", content);
  $("send").disabled = true; $("stop").disabled = false;
  const r = await fetch("/api/chat", { method: "POST", body: JSON.stringify({ inputs: { sessionId, messages } }) });
  const run = await r.json();
  if (r.ok) await follow(run.id); else line("error", run.error);
  $("send").disabled = false; $("stop").disabled = true;
};
$("stop").onclick = () => fetch("/api/stop", { method: "POST", body: JSON.stringify({ sessionId }) });
