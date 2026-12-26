import json,time
seq={}
def turn(b,n,h):
    q=[m["content"] for m in b["messages"] if m["role"]=="user"][0].split()[0]; k=seq[q]=seq.get(q,0)+1
    code={"503":(503,"ServiceUnavailable"),"501":(501,"NotImplemented"),"429a":(429,"TooManyRequests"),"429b":(429,"InsufficientQuota"),"401":(401,"Unauthorized"),"400":(400,"BadRequest"),"409":(409,"IncorrectState")}
    if q=="slow": return {"sleep":3,"calls":[("submit",{"r":"late"})]} if k==1 else {"calls":[("submit",{"r":"in time"})]}
    if q in code and k<=3 or q=="503x": 
        s,c=code[q.replace("x","")]; return {"status":s,"body":{"error":{"code":c,"message":"stand-in: "+c}}}
    return {"calls":[("submit",{"r":"fine after %d"%k})]}
