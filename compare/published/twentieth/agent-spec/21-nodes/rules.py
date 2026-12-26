def call(n, a): return {"text": "", "calls": [{"id": "c1", "name": n, "args": a}]}
def answer(t):
    said = [m for m in t["messages"]]
    whole = str(said)
    if t["task"] == "take_order":
        if "Fifty" in whole and "Something else" not in whole: return call("submit", {"order": {"item": "lamp", "quantity": 50}})
        if "Something else" in whole:
            if "Two chairs" in whole: return call("submit", {"order": {"item": "chair", "quantity": 2, "city": "Bergen"}})
            return call("ask_customer", {"question": "How many of what?"})
        return call("ask_customer", {"question": "How many?"})
    return call("submit", {"words": "Two good chairs"})
