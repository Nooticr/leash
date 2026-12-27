#!/usr/bin/env python3
"""Stand-in for a model server, an HTTP API and an MCP server, on 127.0.0.1.
usage: stand.py PORT SCRIPT.json LOG.jsonl [CERT KEY [CA]]
SCRIPT: {"rules":[{"path":"regex","method":"POST","has":"text in body","replies":[{"status":200,"headers":{},"json":..,"text":"..","delay":s}]}],
         "mcp":{"path":"/mcp","lists":[[tools],[tools]],"calls":{"name":[reply,...]}}}
A reply list goes on in turn, the last one repeated. Every request is logged."""
import json, re, ssl, sys, time, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
port, script, log = int(sys.argv[1]), json.load(open(sys.argv[2])), sys.argv[3]
lock = threading.Lock(); used = {}; t0 = time.time()
open(log, "w").close()
def nxt(key, replies):
    with lock:
        n = used.get(key, 0); used[key] = n + 1
    return replies[min(n, len(replies) - 1)]
class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def send(self, status, body, headers=None):
        b = body if isinstance(body, bytes) else body.encode()
        self.send_response(status)
        hs = {"Content-Type": "application/json"}; hs.update(headers or {})
        for k, v in hs.items(): self.send_header(k, v)
        self.send_header("Content-Length", str(len(b))); self.end_headers()
        if self.command != "HEAD": self.wfile.write(b)
    def any(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode("utf-8", "replace") if n else ""
        try: js = json.loads(body) if body else None
        except Exception: js = None
        with lock:
            with open(log, "a") as f:
                f.write(json.dumps({"t": round(time.time() - t0, 3), "method": self.command, "path": self.path, "headers": dict(self.headers), "body": js if js is not None else body}) + "\n")
        m = script.get("mcp")
        if m and self.path.split("?")[0] == m.get("path", "/mcp"): return self.mcp(m, js)
        for i, r in enumerate(script.get("rules", [])):
            if r.get("method") and r["method"] != self.command: continue
            if not re.search(r["path"], self.path): continue
            if r.get("has") and r["has"] not in body: continue
            a = nxt(i, r["replies"])
            if a.get("delay"): time.sleep(a["delay"])
            if a.get("drop"): self.close_connection = True; self.connection.close(); return
            out = json.dumps(a["json"]) if "json" in a else a.get("text", "")
            return self.send(a.get("status", 200), out, a.get("headers"))
        self.send(404, '{"error":{"message":"no rule"}}')
    do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_HEAD = do_OPTIONS = do_PROPFIND = any
    def mcp(self, m, js):
        if self.command != "POST": return self.send(405, "{}")
        if not isinstance(js, dict): return self.send(400, "{}")
        me, i = js.get("method"), js.get("id")
        if i is None: return self.send(202, "")
        ok = lambda r: self.send(200, json.dumps({"jsonrpc": "2.0", "id": i, "result": r}))
        err = lambda c, s: self.send(200, json.dumps({"jsonrpc": "2.0", "id": i, "error": {"code": c, "message": s}}))
        if me == "initialize":
            return ok({"protocolVersion": js["params"].get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}}, "serverInfo": {"name": "stand", "version": "1"}})
        if me == "tools/list": return ok({"tools": nxt("list", m["lists"])})
        if me == "tools/call":
            name = js["params"]["name"]
            if name not in m.get("calls", {}): return err(-32602, "Unknown tool: " + name)
            a = nxt("call " + name, m["calls"][name])
            if "rpc_error" in a: return err(a["rpc_error"][0], a["rpc_error"][1])
            if a.get("status", 200) != 200: return self.send(a["status"], a.get("text", ""), a.get("headers"))
            return ok({"content": [{"type": "text", "text": a.get("text", "")}], "isError": bool(a.get("isError")), **({"structuredContent": a["structured"]} if "structured" in a else {})})
        if me == "ping": return ok({})
        return err(-32601, "Method not found")
s = ThreadingHTTPServer(("127.0.0.1", port), H)
if len(sys.argv) > 5:
    c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(sys.argv[4], sys.argv[5])
    if len(sys.argv) > 6: c.load_verify_locations(sys.argv[6]); c.verify_mode = ssl.CERT_REQUIRED
    s.socket = c.wrap_socket(s.socket, server_side=True)
s.serve_forever()
