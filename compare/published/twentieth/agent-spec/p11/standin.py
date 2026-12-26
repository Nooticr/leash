def http(m,p,h,b,n):
    if "/orders/7" in p and m=="POST" and n<3: return 503,{"error":"busy"},{}
    if p.endswith("/redirect"): return 302,"",{"location":"http://127.0.0.1:23250/customers/9"}
    if m=="POST" and "/orders/" in p: return 200,{"ok":True},{}
    return 200,m+" "+p,{"content-type":"text/plain"}
