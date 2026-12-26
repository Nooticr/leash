def call(n, a): return {"text": "", "calls": [{"id": "c1", "name": n, "args": a}]}
def answer(t):
    if t["agent"] == "gp_": return call("hand_over", {"to": "pharmacist", "why": "Medicines."})
    return call("submit", {"answer": "I am the " + t["agent"]})
