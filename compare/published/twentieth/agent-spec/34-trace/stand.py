"""The shop (and the program's own listener), on 23342; an OTLP collector on 23343 that is down at first (started by try.sh later)."""
import sys, json, http.server, gzip
log = sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, c, b): b = json.dumps(b).encode(); self.send_response(c); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        if self.path == "/order/gone": return self.out(404, {"error": "no order of ana@x.example, 4111 1111 1111 1111"})
        self.out(200, {"id": self.path.split("/")[-1], "mail": "ana@x.example", "total": {"money": "9.00", "currency": "EUR"}})
    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if self.headers.get("Content-Encoding") == "gzip": raw = gzip.decompress(raw)
        open(log, "a").write(json.dumps({"path": self.path, "type": self.headers.get("Content-Type"), "auth": self.headers.get("Authorization"), "body": json.loads(raw or b"{}")}) + "\n")
        self.out(200, "r-1" if self.path.startswith("/refund") else {})
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
