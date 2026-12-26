import time
def turn(b,n,h):
    p=b["messages"][-1]["content"]; time.sleep(1.5 if "slow" in p.split("\n")[0] else 0.8)
    return {"calls":[("submit",{"summary":"sum of "+p.split("\n")[0].split(": ")[1]})]}
