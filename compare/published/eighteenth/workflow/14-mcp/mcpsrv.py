"""A stand-in MCP server: `mcpsrv.py stdio LOG` or `mcpsrv.py PORT LOG`."""
import http.server,json,sys,os
log=open(sys.argv[2],'a',buffering=1)
def answer(b):
    m=b.get('method'); p=b.get('params') or {}
    log.write(json.dumps({"m":m,"p":p})[:600]+"\n")
    if 'id' not in b: return None
    if m=='initialize': r={"protocolVersion":p.get('protocolVersion','2025-06-18'),"capabilities":{"tools":{},"prompts":{},"resources":{}},"serverInfo":{"name":"stand-in","version":"1"}}
    elif m=='ping': r={}
    elif m=='tools/list': r={"tools":[{"name":"add","description":"Adds","inputSchema":{"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"]}},{"name":"where","description":"The variable","inputSchema":{"type":"object","properties":{}}}]}
    elif m=='tools/call':
        a=p.get('arguments') or {}
        if p['name']=='add': r={"content":[{"type":"text","text":str(a['a']+a['b'])}]}
        elif p['name']=='where': r={"content":[{"type":"text","text":os.environ.get('PLACE','-')+" "+str('SECRET' in os.environ)}]}
        else: return {"jsonrpc":"2.0","id":b['id'],"error":{"code":-32602,"message":"Unknown tool"}}
    elif m=='prompts/list': r={"prompts":[{"name":"greet","arguments":[{"name":"who","required":True}]}]}
    elif m=='prompts/get': r={"messages":[{"role":"user","content":{"type":"text","text":"Greet "+(p.get('arguments')or{}).get('who','?')}}]}
    elif m=='resources/list': r={"resources":[{"uri":"docs://intro","name":"intro"}]}
    elif m=='resources/templates/list': r={"resourceTemplates":[{"uriTemplate":"docs://{name}","name":"doc"}]}
    elif m=='resources/read': r={"contents":[{"uri":p['uri'],"mimeType":"text/plain","text":"about "+p['uri']}]}
    else: return {"jsonrpc":"2.0","id":b['id'],"error":{"code":-32601,"message":"Method not found"}}
    return {"jsonrpc":"2.0","id":b['id'],"result":r}
if sys.argv[1]=='stdio':
    for line in sys.stdin:
        if line.strip():
            o=answer(json.loads(line))
            if o: print(json.dumps(o),flush=True)
else:
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(s,*a): pass
        def do_POST(s):
            n=int(s.headers.get('content-length') or 0); b=json.loads(s.rfile.read(n)); log.write("headers "+json.dumps({k:v for k,v in s.headers.items() if k.lower() in('authorization','mcp-protocol-version','x-team')})+"\n"); o=answer(b)
            d=json.dumps(o).encode() if o else b''
            s.send_response(200 if o else 202); s.send_header('content-type','application/json'); s.send_header('content-length',str(len(d))); s.end_headers(); s.wfile.write(d)
        def do_GET(s): s.send_response(405); s.send_header('content-length','0'); s.end_headers()
        do_DELETE=do_GET
    http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
