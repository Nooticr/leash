import time
def turn(b,n,h): return {"calls":[("submit",{"message":"I read: "+b["messages"][-1]["content"][:200]})]}
def http(m,p,h,b,n):
    time.sleep(1.0)
    return 200, {"user":{"name":"Ana","born":"2001"},"time":"noon","purchases":["cup"],"sale":["lamp"]}[p.split("?")[0].strip("/")], {}
