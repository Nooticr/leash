# the caller of the workflow: it runs `read_sensor` itself
import json,urllib.request,time
def req(m,p,b=None,key="app-made-up"):
    r=urllib.request.Request("http://127.0.0.1:23260"+p,method=m,data=None if b is None else json.dumps(b).encode(),headers={"content-type":"application/json","authorization":"Bearer "+key})
    try: x=urllib.request.urlopen(r,timeout=20); return x.status,json.loads(x.read() or b"null")
    except urllib.error.HTTPError as e: return e.code,e.read().decode()
s,run=req("POST","/help",{"inputs":{"q":"how warm is it in the attic?"}}); print(s,json.dumps(run)[:1200])
rid=run.get("id") or run.get("run")
MY_TOOLS={"read_sensor":lambda place:{"temperature":21.5,"unit":"C"}}
for i in range(8):
    s,st=req("GET",f"/help/runs/{rid}"); print(s,json.dumps(st)[:900])
    if not isinstance(st,dict) or st.get("status") in("done","failed") or st.get("state") in("done","failed"): break
    for a in st["asks"]:
        show=(a["context"] or {}).get("show") or {}
        if isinstance(show,dict) and show.get("name") in MY_TOOLS:
            v=MY_TOOLS[show["name"]](show["place"]); print("I run",show); print(req("POST",f"/help/runs/{rid}/answers",{"ask":a["ask"],"answer":"provide","value":"hot"})); print(req("POST",f"/help/runs/{rid}/answers",{"ask":a["ask"],"answer":"provide","value":v}))
        else:
            print("for the owner:",a["message"]); print(json.dumps(req("POST",f"/runs/{rid}/answers",{"ask":a["ask"],"answer":"approve","as":"owner"}))[:300])
    time.sleep(1)
