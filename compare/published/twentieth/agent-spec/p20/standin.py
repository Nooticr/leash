import json
def turn(b,n,h):
    if b.get("tools"): return {"calls":[("submit",{"m":{"mood":"calm","score":7}})]}
    if b.get("response_format"): return {"text":json.dumps({"m":{"mood":"calm","score":7}})} if "mood" in json.dumps(b["response_format"]) else {"text":json.dumps({"text":"Done."})}
    return {"text":"Done, as raw words."}
def http(m,p,h,b,n): return 200,{"id":7,"item":"tea","total":4.5},{"x-part":"p"}
