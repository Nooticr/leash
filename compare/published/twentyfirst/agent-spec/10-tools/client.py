# the caller of the workflow: it begins a run, does the tools the run asks it for, and gives back what they gave
import json,time,urllib.request
B='http://127.0.0.1:30110'
def http(m,p,b=None):
    r=urllib.request.Request(B+p,data=json.dumps(b).encode() if b is not None else None,method=m,headers={'Authorization':'Bearer made-up'})
    try: return json.load(urllib.request.urlopen(r,timeout=10))
    except urllib.error.HTTPError as e: return {'status':e.code,**json.load(e)}
TOOLS={'get_location':lambda a:{'lat':45.7,'lon':4.8},'show_text':lambda a:(print('   SCREEN:',a['text']),True)[1]}
rid=http('POST','/runs',{'workflow':'weather_here','inputs':{},'as':'app'})['id']; off=True
for _ in range(100):
    s=http('GET',f'/runs/{rid}?as=app&values=yes')
    if s['state'] in('done','failed','cancelled'): break
    for q in s.get('pending') or []:
        name,args=q['message'],q['context']['show']
        if name=='show_text' and off:    # a tool that fails here: the agent hears why
            off=False; a={'answer':'reject','reason':'the screen is off'}
        else: a={'answer':'provide','value':TOOLS[name](args)}
        print('client tool',name,args,a,'->',http('POST',f'/runs/{rid}/answers',{'ask':q['id'],'as':'app',**a}))
    time.sleep(0.2)
print(s['state'],json.dumps(s.get('result')))
