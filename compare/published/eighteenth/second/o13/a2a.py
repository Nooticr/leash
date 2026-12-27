import json,time
J={'content-type':'application/json'}; T={}
U='http://127.0.0.1:22517'
card={"protocolVersion":"0.3.0","name":"Pricer","description":"Prices things","url":U+"/rpc","preferredTransport":"JSONRPC","version":"1.0","capabilities":{"streaming":False,"pushNotifications":True},"defaultInputModes":["text/plain","application/json"],"defaultOutputModes":["application/json"],"skills":[{"id":"price","name":"Price","description":"prices","tags":["p"]}],"supportsAuthenticatedExtendedCard":True}
def task(id,state,art=None,msg=None):
    t={"id":id,"contextId":"c-"+id,"kind":"task","status":{"state":state}}
    if msg: t["status"]["message"]={"kind":"message","messageId":"m","role":"agent","parts":[{"kind":"text","text":msg}]}
    if art is not None: t["artifacts"]=[{"artifactId":"a","parts":[{"kind":"data","data":art}]}]
    return t
def answer(m,p,h,b):
    if p.startswith('/.well-known/'): return (200,J,json.dumps(card)) if 'agent' in p else (404,{},'')
    if m!='POST': return 404,{},''
    if h.get('Authorization')!='Bearer pk': return 401,J,'{}'
    r=json.loads(b); q=r.get('params') or {}; me=r['method']
    def ok(x): return 200,J,json.dumps({"jsonrpc":"2.0","id":r.get('id'),"result":x})
    if me=='message/send':
        txt=json.dumps(q); id='t%d'%(len(T)+1)
        tid=(q.get('message') or {}).get('taskId')
        if tid: T[tid]=('working',time.time()); return ok(task(tid,'working'))
        if 'never' in txt: T['t9']=('working',time.time()); return ok(task('t9','working'))
        if 'sofa' in txt: T[id]=('input-required',time.time()); return ok(task(id,'input-required',msg='Which colour?'))
        T[id]=('working',time.time()); return ok(task(id,'working'))
    if me=='tasks/get':
        s,t0=T.get(q['id'],('unknown',0))
        if s=='working' and time.time()-t0>3 and q['id']!='t9': return ok(task(q['id'],'completed',{"item":"table","amount":{"money":"120.00","currency":"EUR"}}))
        return ok(task(q['id'],s))
    if me=='tasks/cancel': T[q['id']]=('canceled',0); return ok(task(q['id'],'canceled'))
    if me=='tasks/list': return ok({"tasks":[task(i,s[0]) for i,s in T.items()]})
    if me in('message/stream','tasks/resubscribe'):
        ev=''.join('data: '+json.dumps({'jsonrpc':'2.0','id':r.get('id'),'result':x})+'\n\n' for x in [task('t9','working'),task('t9','completed',{'item':'x'})])
        return 200,{'content-type':'text/event-stream'},ev
    if me=='tasks/pushNotificationConfig/set': return ok(q)
    if me=='agent/getAuthenticatedExtendedCard': return ok(card)
    return 200,J,json.dumps({"jsonrpc":"2.0","id":r.get('id'),"error":{"code":-32601,"message":"no "+me}})
