"""An MCP server of my own, no library.
mcp.py stdio                              over its standard input and output
mcp.py PORT LOG http|sse [tls|mtls] [busy=N] [oauth=ISSUER]"""
import sys, json, os, ssl, queue, threading, http.server, uuid, urllib.request
TOOLS = [{"name": "stock_left", "description": "How many are left.", "inputSchema": {"type": "object", "properties": {"sku": {"type": "string"}}, "required": ["sku"]}},
         {"name": "who_am_i", "description": "What the server knows of its caller.", "inputSchema": {"type": "object", "properties": {}}}]
def answer(m, seen):
    k, p = m.get("method"), m.get("params") or {}
    if k == "initialize": seen["client"] = p.get("clientInfo"); r = {"protocolVersion": p.get("protocolVersion") if p.get("protocolVersion") in ("2024-11-05", "2025-03-26", "2025-06-18") else "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "stand", "version": "1"}}
    elif k == "tools/list": r = {"tools": TOOLS}
    elif k == "ping": r = {}
    elif k == "tools/call": r = {"content": [{"type": "text", "text": "12" if p["name"] == "stock_left" else json.dumps(seen, sort_keys=True)}]}
    else: return {"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no such method " + str(k)}}
    return {"jsonrpc": "2.0", "id": m["id"], "result": r}
if sys.argv[1] == "stdio":
    seen = {"cwd": os.path.basename(os.getcwd()), "args": sys.argv[2:], "place": os.getenv("PLACE"), "token": os.getenv("TOKEN"), "other": os.getenv("NOT_FOR_IT")}
    for l in sys.stdin:
        m = json.loads(l)
        if "id" in m and "method" in m: print(json.dumps(answer(m, seen)), flush=True)
    sys.exit()
port, log, kind, flags = int(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4:]
busy = [int(f[5:]) for f in flags if f.startswith("busy=")] or [0]; oauth = ([f[6:] for f in flags if f.startswith("oauth=")] or [None])[0]
S = "https" if {"tls", "mtls"} & set(flags) else "http"; ME = f"{S}://127.0.0.1:{port}"; out = {}
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def note(self, b, code):
        peer = self.connection.getpeercert() if S == "https" else None
        open(log, "a").write(json.dumps({"m": self.command, "path": self.path, "code": code, "headers": {k.lower(): v for k, v in self.headers.items() if k.lower() in ("authorization", "x-shop", "x-secret", "mcp-session-id", "mcp-protocol-version", "accept", "user-agent")}, "peer": peer and dict(x[0] for x in peer.get("subject", ())), "body": b}) + "\n")
    def out(self, code, body, ct="application/json", **h):
        b = body.encode(); self.send_response(code); self.send_header("Content-Type", ct)
        for k, v in h.items(): self.send_header(k.replace("_", "-"), v)
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def allowed(self):
        if not oauth: return True
        t = (self.headers.get("Authorization") or "").removeprefix("Bearer ")
        try: urllib.request.build_opener(urllib.request.ProxyHandler({})).open(urllib.request.Request(oauth + "/events", headers={"Authorization": "Bearer " + t})); return True
        except Exception: return False
    def deny(self, b):
        self.note(b, 401); self.out(401, "{}", WWW_Authenticate=f'Bearer resource_metadata="{ME}/.well-known/oauth-protected-resource/mcp", scope="stock.read"')
    def do_GET(self):
        if "/.well-known/oauth-protected-resource" in self.path and oauth:
            self.note(None, 200); return self.out(200, json.dumps({"resource": ME + "/mcp", "authorization_servers": [oauth], "scopes_supported": ["stock.read", "stock.write"]}))
        if kind == "sse" and self.path == "/sse":
            if not self.allowed(): return self.deny(None)
            self.note(None, 200); s = uuid.uuid4().hex; q = out[s] = queue.Queue()
            self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.send_header("Connection", "close"); self.end_headers()
            self.wfile.write(f"event: endpoint\ndata: /messages?s={s}\n\n".encode()); self.wfile.flush()
            try:
                while True:
                    m = q.get(timeout=60); self.wfile.write(f"event: message\ndata: {json.dumps(m)}\n\n".encode()); self.wfile.flush()
            except Exception: pass
            self.close_connection = True; return
        self.note(None, 405); self.out(405, "{}")
    def do_POST(self):
        b = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or "{}")
        if kind == "sse" and self.path == "/sse": self.note(b, 405); return self.out(405, "{}")
        if not self.allowed(): return self.deny(b)
        if b.get("method") == "tools/call" and busy[0] > 0: busy[0] -= 1; self.note(b, 503); return self.out(503, "busy", Retry_After="1")
        self.note(b, 200); seen = {"headers": {k.lower(): v for k, v in self.headers.items() if k.lower().startswith("x-")}}
        if kind == "sse":
            s = self.path.split("s=")[-1]
            if "id" in b: out[s].put(answer(b, seen))
            return self.out(202, "")
        if "id" not in b: return self.out(202, "")
        a = answer(b, seen); h = {"Mcp_Session_Id": "sess-1"} if b["method"] == "initialize" else {}
        self.out(200, f"event: message\ndata: {json.dumps(a)}\n\n", "text/event-stream", **h)
    def do_DELETE(self): self.note(None, 200); self.out(200, "{}")
s = http.server.ThreadingHTTPServer(("127.0.0.1", port), H); s.daemon_threads = True
if S == "https":
    D = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tls"); c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(D + "/server.pem", D + "/server.key")
    if "mtls" in flags: c.load_verify_locations(D + "/ca.pem"); c.verify_mode = ssl.CERT_REQUIRED
    s.socket = c.wrap_socket(s.socket, server_side=True)
s.serve_forever()
