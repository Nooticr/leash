import json,sys
from http.server import BaseHTTPRequestHandler, HTTPServer
class H(BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        P={"type":"https://desk.example/errors/closed","title":"The shop is closed","status":409,"detail":"open again at 9","instance":"/orders/A-17"}
        k=s.path.strip('/')
        c,ct,b={'problem':(409,'application/problem+json',P),'typeonly':(422,'application/problem+json',{"type":"https://desk.example/errors/odd","title":"Odd"}),
          'code':(409,'application/json',{"error":{"code":"card_declined","message":"no money"}}),'blank':(422,'application/problem+json',{"type":"about:blank","title":"Unprocessable","detail":"d"})}[k]
        d=json.dumps(b).encode(); s.send_response(c); s.send_header('content-type',ct); s.send_header('content-length',str(len(d))); s.end_headers(); s.wfile.write(d)
HTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
