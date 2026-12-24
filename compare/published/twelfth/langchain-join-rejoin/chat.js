const $ = id => document.getElementById(id)
let thread = sessionStorage.getItem("activeThreadId")
let feed = null, connected = true, loading = false, partial = null

function status() {
  $("status").textContent = (connected ? "Connected" : "Disconnected: this is a snapshot") + (loading ? " - answering" : "")
  $("leave").disabled = !connected; $("join").disabled = connected || !thread; $("stop").disabled = !loading
}
function line(role, text) {
  const p = document.createElement("p"); p.className = role; p.textContent = text; $("messages").append(p); return p
}
function detach() { if (feed) { feed.close(); feed = null } }

function follow(events) {
  detach(); loading = true; status()
  const es = feed = new EventSource(events)
  const read = f => e => { if (es === feed) f(JSON.parse(e.data)) }
  const over = () => { detach(); loading = false; partial = null; status() }
  es.addEventListener("token", read(d => { partial ??= line("assistant", ""); partial.textContent = (d.begins ? "" : partial.textContent) + d.text }))
  es.addEventListener("taken_back", read(() => { partial?.remove(); partial = null }))
  es.addEventListener("step", read(d => { if (d.state === "done") { partial ??= line("assistant", ""); partial.textContent = d.result } }))
  es.addEventListener("done", read(over))
  es.addEventListener("cancelled", read(() => { partial?.remove(); over() }))
  es.addEventListener("failed", read(d => { partial?.remove(); over(); $("error").textContent = d.error }))
}

function leave() {                       // the agent goes on; only this page stops listening
  detach(); partial?.remove(); partial = null; connected = loading = false; status()
}
async function rejoin() {                // the thread again, and its running run if there is one
  if (!thread) return status()
  detach()
  const r = await fetch("/threads/" + thread, { signal: AbortSignal.timeout(5000) }).catch(() => null)
  if (!r) { $("error").textContent = "Could not rejoin"; connected = false; return status() }
  if (r.status === 404) { forget(); $("error").textContent = "That conversation is gone"; return }
  const t = await r.json()
  $("messages").textContent = ""; partial = null; connected = true; loading = t.loading
  t.messages.forEach(m => line(m.role, m.text))
  if (t.loading) follow(t.events); else status()
}
function forget() { detach(); thread = null; sessionStorage.removeItem("activeThreadId"); $("messages").textContent = ""; partial = null; connected = true; loading = false; status() }

$("ask").onsubmit = async e => {
  e.preventDefault(); const text = $("text").value; $("error").textContent = ""
  const r = await fetch("/messages", { method: "POST", body: JSON.stringify(thread ? { text, thread } : { text }) })
  const b = await r.json()
  if (!r.ok) { $("error").textContent = b.error; return }
  thread = b.thread; sessionStorage.setItem("activeThreadId", thread)
  $("text").value = ""; connected = true; line("user", text); follow(b.events)
}
$("leave").onclick = leave
$("join").onclick = rejoin
$("stop").onclick = () => fetch("/threads/" + thread + "/stop", { method: "POST" })
$("fresh").onclick = () => { forget(); $("error").textContent = "" }
document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") rejoin(); else leave() })
const given = new URLSearchParams(location.search).get("thread")      // another device, given the id
if (given) { thread = given; sessionStorage.setItem("activeThreadId", given) }
rejoin()
