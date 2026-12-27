import re
def answer(t):
    name = [x for x in t["tools"] if x["name"] == "submit"][0]
    out = list((name.get("schema") or name.get("parameters") or {"properties": {"s": 0}})["properties"])[0]
    return {"text": "", "calls": [{"id": "c", "name": "submit", "args": {out: "%s wrote %d words of %s here" % (t["agent"], len(t["messages"]), t["task"])}}]}
