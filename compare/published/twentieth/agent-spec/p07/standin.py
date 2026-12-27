def turn(b,n,h):
    names=[t["function"]["name"] for t in b.get("tools",[])]
    k=[t for t in b["tools"] if t["function"]["name"]=="submit"][0]["function"]["parameters"]["properties"]
    return {"calls":[("submit",{list(k)[0]:"fine"})]}
