"""A service that says back whatever it is told, keys and all; and a model that does."""
import sys, json, http.server
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, b): b = json.dumps(b).encode(); self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self): open(sys.argv[2], "a").write(self.path + " " + str({k: v for k, v in self.headers.items()}) + "\n"); self.out("auth " + str(self.headers.get("Authorization")) + " partner " + str(self.headers.get("X-Partner-Token")))
    def do_POST(self):
        t = json.loads(self.rfile.read(int(self.headers["Content-Length"]))); open(sys.argv[2], "a").write("model " + str(self.headers.get("Authorization")) + " " + t["messages"][0]["text"][:200] + "\n")
        self.out({"text": "", "calls": [{"id": "1", "name": "submit", "args": {"said": "my key is " + str(self.headers.get("Authorization"))}}]})
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
