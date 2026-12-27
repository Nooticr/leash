import json,sys
from http.server import BaseHTTPRequestHandler, HTTPServer
class H(BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_POST(s):
        b=json.loads(s.rfile.read(int(s.headers['content-length']))); print(s.path,b.get('text',b),flush=True)
        d=json.dumps("R-1" if s.path=='/reserve' else "ok").encode(); s.send_response(200); s.send_header('content-type','application/json'); s.send_header('content-length',str(len(d))); s.end_headers(); s.wfile.write(d)
HTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
