const list = document.getElementById("said");
const form = document.getElementById("ask");
const session = crypto.randomUUID();
const add = (who, text) => { const li = document.createElement("li"); li.textContent = who + ": " + text; list.append(li); };
form.addEventListener("submit", async (e) => {
  e.preventDefault();
  const message = form.message.value.trim();
  if (!message) return;
  form.reset();
  add("you", message);
  const r = await fetch("/chat", { method: "POST", body: JSON.stringify({ session, message }) });
  add("assistant", r.ok ? await r.text() : "error: " + await r.text());
});
