import json
def turn(b,n,h):
    names=[t["function"]["name"] for t in b.get("tools",[])]
    ms=b["messages"]; k=sum(1 for m in ms if m["role"]=="tool")
    last=ms[-1]["content"] if ms[-1]["role"]=="tool" else ""
    if "ask_user" in names:
        if k==0: return {"calls":[("ask_user",{"question":"Where do you want to go?"})]}
        if k==1: return {"calls":[("ask_user",{"question":"To "+last+"; for how many nights?"})]}
        first=[m["content"] for m in ms if m["role"]=="tool"][0]
        return {"calls":[("submit",{"trip":{"city":first,"nights":int(last)}})]}
    if k==0: return {"calls":[("square_root",{"x":16}),("lookup",{"word":"root"}),("box_square_root",{"x":16})]}
    return {"calls":[("submit",{"answer":"tools "+",".join(names)+" said "+"|".join(str(m["content"]) for m in ms if m["role"]=="tool")[:300]})]}
def http(m,p,h,b,n): return 200, "4.0", {"content-type":"application/json"}
