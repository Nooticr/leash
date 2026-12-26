def call(n, a): return {"text": "", "calls": [{"id": "c%s" % n, "name": n, "args": a}]}
def answer(t):
    done = sum(len(m.get("results") or []) for m in t["messages"])
    if t["task"] == "quiet": return call("submit", {"q": "quiet-words"})
    if t["task"] == "verdict": return call("submit", {"v": "Yes, pay-it-back."})
    return [call("look", {"id": "o-1"}), call("refund", {"id": "o-1"}), call("submit", {"answer": "Paid back."})][min(done, 2)]
