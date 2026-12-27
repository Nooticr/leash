# searxng, /embeddings (words hashed), and the agent
import json,sys,http.server
LOG=open(sys.argv[2],'w'); n=0
def vec(t):
    v=[0.0]*64
    for w in t.lower().replace('.',' ').replace('?',' ').split(): v[sum(map(ord,w))%64]+=1
    return v
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def go(s):
        b=s.rfile.read(int(s.headers.get('content-length') or 0)).decode(); LOG.write(json.dumps({'m':s.command,'p':s.path,'b':b})+'\n'); LOG.flush()
        if '/search' in s.path: r={'results':[{'title':'Names','url':'https://docs.example.com/names','content':'by date'},{'title':'Spam','url':'https://spam.example/x','content':'buy'},{'title':'Near','url':'https://docs.example.com.evil.example/x','content':'evil'}]}
        elif 'embeddings' in s.path:
            i=json.loads(b)['input']; i=[i] if isinstance(i,str) else i; r={'object':'list','model':'e','data':[{'object':'embedding','index':k,'embedding':vec(t)} for k,t in enumerate(i)],'usage':{'prompt_tokens':1,'total_tokens':1}}
        else:
            q=json.loads(b); last=q['messages'][-1]; names=[t['name'] for t in q['tools']]
            if last['role']=='tool_results': r={'text':'','calls':[{'id':'9','name':'submit','args':{'said':'done'}}]}
            elif 'web_search' in names: r={'text':'','calls':[{'id':'1','name':'web_search','args':{'query':'names of pages'}}]}
            elif 'vector_retrieval_tool' in names: r={'text':'','calls':[{'id':'1','name':'vector_retrieval_tool','args':{'query':'refund of a lamp'}}]}
            else: r={'text':'','calls':[{'id':'9','name':'submit','args':{'said':'done'}}]}
        d=json.dumps(r).encode(); s.send_response(200); s.send_header('content-type','application/json'); s.send_header('content-length',str(len(d))); s.end_headers(); s.wfile.write(d)
    do_GET=do_POST=go
http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
