import json
def turn(b, n, h):
    msgs = b["messages"]
    if msgs[-1]["role"] == "tool": 
        t = "zurich: " + msgs[-1]["content"]
        names = [x["function"]["name"] for x in b.get("tools", [])]
        return {"calls": [("submit", {"forecast": t})]} if "submit" in names else {"text": t}
    return {"calls": [("get_weather", {"city": "zurich"})]}
def http(m, p, h, b, n): return 200, json.dumps("sunny"), {"content-type": "application/json"}
