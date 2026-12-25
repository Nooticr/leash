import json
def answer(m,p,h,b): return 409,{'content-type':'application/problem+json'},json.dumps({"type":"https://errors.example/sold-out","title":"Sold out","status":409,"detail":"no lamp left","instance":"/orders/7"})
