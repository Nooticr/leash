const $ = id => document.getElementById(id), api = async (method, path, body) => {
  const r = await fetch(path, { method, body: body && JSON.stringify(body) }), b = await r.json()
  if (!r.ok) throw new Error(b.error || r.status); return b
}
let thread = sessionStorage.getItem("thread"), mine = [], local = [], feed = null, on = null, words = "", seen = null, onCreated = null

function draw(t) {
  seen = t
  $("messages").replaceChildren(...t.messages.map(m => p(m.role, m.text)), ...(on ? [p("assistant", words)] : []))
  const all = [...t.queue, ...local.map((text, i) => ({ id: "local" + i, text, createdAt: "", here: i }))]
  $("panel").hidden = !all.length; $("count").textContent = `Queued messages (${all.length})`
  $("warn").textContent = all.length > 10 ? "That is a long queue" : ""
  $("queue").replaceChildren(...all.map(e => {                    // <ol> numbers them
    const li = document.createElement("li"), b = document.createElement("button")
    li.textContent = e.text.slice(0, 40) + (e.text.length > 40 ? "… " : " ") + (e.createdAt && new Date(e.createdAt).toLocaleTimeString()) + " "
    b.textContent = "Cancel"; b.className = "cancel"
    b.onclick = () => e.here === undefined ? api("DELETE", "/queue/" + e.id).then(look) : (local.splice(e.here, 1), draw(seen))
    li.append(b); return li
  }))
  $("status").textContent = t.running ? "answering" : ""
}
const p = (c, text) => Object.assign(document.createElement("p"), { className: c, textContent: text })

async function look() {
  if (!thread) return draw({ messages: [], queue: [] })
  const asked = thread, t = await api("GET", "/threads/" + thread); if (asked !== thread) return
  if (t.running && t.running !== on) follow(t.running, t.events)
  if (!t.running && on) { feed.close(); on = null }
  draw(t)
  if (!t.running && !t.queue.length && local.length) send(local.shift())
}
function follow(run, events) {
  feed?.close(); on = run; words = ""; const es = feed = new EventSource(events)
  es.addEventListener("token", e => { const d = JSON.parse(e.data); words = (d.begins ? "" : words) + d.text; $("messages").lastChild.textContent = words })
  es.addEventListener("taken_back", () => { words = "" })
  for (const end of ["done", "failed", "cancelled"]) es.addEventListener(end, () => { es.close(); if (on === run) on = null; look() })
}
let line = Promise.resolve()                                     // one request after the other: they are queued as they were typed
const send = (text, strategy) => line = line.then(() => post(text, strategy))
async function post(text, strategy = "enqueue") {
  $("error").textContent = ""
  try {
    const b = await api("POST", "/messages", { text, strategy, ...(thread && { thread }) })
    thread = b.thread; sessionStorage.setItem("thread", thread); mine.push(b.id)
    const f = onCreated; onCreated = null; f?.(b.run)
    look()
  } catch (e) { $("error").textContent = e.message }
}
$("ask").onsubmit = e => {
  e.preventDefault(); const text = $("text").value; $("text").value = ""; $("text").focus()
  if ($("local").checked && seen?.running) { local.push(text); draw(seen) } else send(text, $("interrupt").checked ? "interrupt" : "enqueue")
}
$("clear").onclick = () => { local = []; api("DELETE", `/threads/${thread}/queue`).then(look) }
$("stop").onclick = () => api("POST", `/threads/${thread}/stop`).then(look)
$("follow").onclick = () => {
  onCreated = async run => { for (const t of ["Give me a simple analogy."]) { await new Promise(r => setTimeout(r, 100)); send(t) } }
  send("What is quantum computing?")
}
$("fresh").onclick = async () => {                                // what this page queued for the old one goes
  const old = mine; mine = []; local = []; thread = null; on = null; feed?.close(); sessionStorage.removeItem("thread"); look()
  await Promise.all(old.map(id => api("DELETE", "/queue/" + id)))
}
const given = new URLSearchParams(location.search).get("thread"); if (given) { thread = given; sessionStorage.setItem("thread", given) }
look(); setInterval(look, 1000)
