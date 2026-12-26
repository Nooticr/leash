import json
k=0
def turn(b,n,h):
    global k; k+=1
    hp={1:"fast",2:-3,3:1400,4:1400}.get(k,1400)
    car={"car":{"brand":"Pininfarina","model":"Battista","hp":hp}}
    if b.get("tools"): return {"calls":[("submit",car)]}
    return {"text":json.dumps(car)}
