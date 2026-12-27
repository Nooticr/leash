const said = document.getElementById("said"), form = document.getElementById("ask"), box = document.getElementById("message");
const thread = sessionStorage.thread || (sessionStorage.thread = Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, "0")).join(""));
function say(text, who) { const li = document.createElement("li"); li.className = who; li.textContent = text; said.append(li); li.scrollIntoView(); return li; }
form.addEventListener("submit", async e => {
  e.preventDefault();
  const message = box.value; box.value = ""; say(message, "me");
  const li = say("…", "agent");
  try {
    const r = await fetch("/chat", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ message, thread }) });
    li.textContent = r.ok ? await r.text() : "Something went wrong. Please try again.";
  } catch { li.textContent = "Something went wrong. Please try again."; }
});
