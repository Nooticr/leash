import json
def turn(b,n,h):
    ms=b["messages"]; tools=[m["content"] for m in ms if m["role"]=="tool"]; k=len(tools)
    if k==0: return {"calls":[("read_sensor",{"place":"attic"})]}
    if k==1: r=json.loads(tools[0]); return {"calls":[("in_words",r),("expr",{"args":["3","+","4"]})]}
    if k==3: return {"calls":[("refund",{"order":"A1"})]}
    return {"calls":[("submit",{"r":" | ".join(tools)[:300]})]}
def http(m,p,h,b,n): return 200, "refunded "+str(b), {"content-type":"text/plain"}
