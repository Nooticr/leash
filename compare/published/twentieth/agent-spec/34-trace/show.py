import sys, json
spans = []
for l in open(sys.argv[1]):
    d = json.loads(l)
    for rs in d["body"].get("resourceSpans", []):
        for ss in rs["scopeSpans"]: spans += ss["spans"]
val = lambda v: next(iter(v.values()))
print(len(spans), "spans; trace ids", {s["traceId"] for s in spans})
by = {s["spanId"]: s for s in spans}
def depth(s): return 0 if s.get("parentSpanId") not in by else 1 + depth(by[s["parentSpanId"]])
for s in sorted(spans, key=lambda s: int(s["startTimeUnixNano"])):
    ms = (int(s["endTimeUnixNano"]) - int(s["startTimeUnixNano"])) // 10**6
    print("  " * depth(s) + s["name"], f"{ms}ms", s.get("status"), "|", " ".join(f'{a["key"]}={str(val(a["value"]))[:int(sys.argv[2])]}' for a in s.get("attributes", [])), "| EV", [(e["name"], [f'{a["key"]}={str(val(a["value"]))[:60]}' for a in e.get("attributes", [])]) for e in s.get("events", [])])
