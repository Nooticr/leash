def turn(b,n,h):
    names=[t["function"]["name"] for t in b.get("tools",[])]; ms=b["messages"]; tools=[m["content"] for m in ms if m["role"]=="tool"]
    mine=[x for x in names if x not in("calc","submit")]
    if len(tools)==0 and mine: return {"calls":[(mine[0],{"city":"rome"} if mine[0]=="weather" else {"a":1})]}
    return {"calls":[("submit",{"r":"offered "+"; ".join(t["function"]["name"]+" = "+t["function"]["description"] for t in b["tools"] if t["function"]["name"] in mine)+" | "+" | ".join(tools)[:300]})]}
