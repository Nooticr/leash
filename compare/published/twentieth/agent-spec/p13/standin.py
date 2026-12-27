import json,urllib.parse
def vec(t): return [1.0 if w in t.lower() else 0.0 for w in ("money","back","lamp","broken","hour","light")]
def turn(b,n,h):
    ms=b["messages"]; tools=[m["content"] for m in ms if m["role"]=="tool"]
    if not tools: return {"calls":[("web_search",{"query":"lamp"}),("vector_retrieval",{"query":"broken light"})]}
    return {"calls":[("submit",{"r":" | ".join(tools)[:600]})]}
def http(m,p,h,b,n):
    if p.endswith("/embeddings"):
        i=b["input"]; i=i if isinstance(i,list) else [i]
        return 200,{"data":[{"index":k,"embedding":vec(t)} for k,t in enumerate(i)],"model":"emb","usage":{"prompt_tokens":1,"total_tokens":1}},{}
    if p.startswith("/search"): return 200,{"results":[{"title":"Lamps","url":"https://docs.shop.example/lamps","content":"all lamps"},{"title":"Spam","url":"https://spam.example/x","content":"buy"}]},{}
    return 404,{},{}
