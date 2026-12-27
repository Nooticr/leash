import json
def turn(b,n,h):
    names=[list(t["function"]["parameters"]["properties"])[0] for t in b["tools"] if t["function"]["name"]=="submit"]
    who=b["model"]; k=len([m for m in b["messages"] if m["role"] in("user","assistant")])
    return {"calls":[("submit",{names[0]:f"{who} read {k} messages"})]}
