# a stand-in agent of A2A 0.3. a2a.py PORT [nocard]
import json,sys,uuid,time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
P=int(sys.argv[1]); NOCARD='nocard' in sys.argv
T={}; PC={}
CARD=lambda: {"protocolVersion":"0.3.0","name":"Stand-in","description":"d","version":"1","url":f"http://127.0.0.1:{P}/rpc","preferredTransport":"JSONRPC",
 "capabilities":{"streaming":True,"pushNotifications":True},"supportsAuthenticatedExtendedCard":True,"defaultInputModes":["text"],"defaultOutputModes":["text"],
 "skills":[{"id":"t","name":"translate","description":"d","tags":[]}]}
def task(i): t=T[i]; return {"kind":"task","id":i,"contextId":t["ctx"],"status":{"state":t["state"]},"artifacts":[{"artifactId":"a","parts":[{"kind":"text","text":t["text"]}]}] if t["text"] else []}
class H(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*a): pass
    def js(self,c,o):
        b=json.dumps(o).encode(); self.send_response(c); self.send_header('content-type','application/json'); self.send_header('content-length',str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        print('GET',self.path,self.headers.get('authorization'),flush=True)
        if NOCARD or not self.path.endswith(('agent-card.json','mycard.json')): return self.js(404,{"error":"no"})
        self.js(200,CARD())
    def do_POST(self):
        r=json.loads(self.rfile.read(int(self.headers['content-length'])))
        print('POST',self.path,self.headers.get('authorization'),json.dumps(r),flush=True)
        if self.headers.get('authorization')!='Bearer k-r1': return self.js(401,{"error":"key"})
        m,p,i=r['method'],r.get('params') or {},r['id']
        ok=lambda x: self.js(200,{"jsonrpc":"2.0","id":i,"result":x})
        er=lambda c,t: self.js(200,{"jsonrpc":"2.0","id":i,"error":{"code":c,"message":t}})
        def sse(evs):
            self.send_response(200); self.send_header('content-type','text/event-stream'); self.send_header('connection','close'); self.end_headers()
            for e in evs: self.wfile.write(('data: '+json.dumps({"jsonrpc":"2.0","id":i,"result":e})+'\n\n').encode()); self.wfile.flush(); time.sleep(.2)
            self.close_connection=True
        if m in('message/send','message/stream'):
            t=p['message'].get('taskId') or 't-'+uuid.uuid4().hex[:6]; said=''.join(x.get('text','') for x in p['message']['parts'])
            T[t]={"ctx":p['message'].get('contextId') or 'c1',"state":"working","text":""}
            if m=='message/send': return ok(task(t))
            c=T[t]['ctx']; evs=[task(t),{"kind":"artifact-update","taskId":t,"contextId":c,"artifact":{"artifactId":"a","parts":[{"kind":"text","text":"Bon"}]}},
              {"kind":"artifact-update","taskId":t,"contextId":c,"append":True,"artifact":{"artifactId":"a","parts":[{"kind":"text","text":"jour"}]}},
              {"kind":"status-update","taskId":t,"contextId":c,"status":{"state":"completed"},"final":True}]
            T[t].update(state="completed",text="Bonjour"); return sse(evs)
        if m=='tasks/list': return ok({"tasks":[task(t) for t in T],"nextPageToken":""})
        if m.startswith('tasks/'):
            t=p.get('id') if 'pushNotification' not in m or m.endswith(('get','list','delete')) else p.get('taskId')
            if t not in T: return er(-32001,'Task not found')
            if m=='tasks/get': T[t].update(state="completed",text="Bonjour"); return ok(task(t))
            if m=='tasks/cancel':
                if T[t]['state']=='completed': return er(-32002,'Task cannot be canceled')
                T[t]['state']='canceled'; return ok(task(t))
            if m=='tasks/resubscribe': return sse([{"kind":"status-update","taskId":t,"contextId":"c1","status":{"state":"working"},"final":False},{"kind":"status-update","taskId":t,"contextId":"c1","status":{"state":"completed"},"final":True}])
            if m.endswith('set'): PC[t]={"taskId":t,"pushNotificationConfig":{"id":"p1",**p['pushNotificationConfig']}}; return ok(PC[t])
            if m.endswith('Config/get'): return ok(PC[t])
            if m.endswith('Config/list'): return ok([PC[t]] if t in PC else [])
            if m.endswith('delete'): PC.pop(t,None); return ok(None)
        if m=='agent/getAuthenticatedExtendedCard': return ok({**CARD(),"name":"Stand-in, extended"})
        er(-32601,'Method not found')
ThreadingHTTPServer(('127.0.0.1',P),H).serve_forever()
