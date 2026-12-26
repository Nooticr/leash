def turn(b,n,h):
    p=b["messages"][-1]["content"]
    return {"calls":[("submit",{"said":"I read: "+p[:120]})]}
