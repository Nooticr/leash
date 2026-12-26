# A stand-in A2A 0.3 agent: a2a.py PORT LOG [tls-dir]
import sys, json, time, uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
port, log = int(sys.argv[1]), sys.argv[2]
tls = sys.argv[3] if len(sys.argv) > 3 else None
base = ("https" if tls else "http") + f"://127.0.0.1:{port}"
tasks, n = {}, {"send": 0}
CARD = {"protocolVersion": "0.3.0", "name": "Pricing", "description": "Prices furniture", "url": base + "/", "version": "1", "preferredTransport": "JSONRPC",
        "capabilities": {"streaming": False}, "defaultInputModes": ["text/plain"], "defaultOutputModes": ["text/plain", "application/json"],
        "skills": [{"id": "price", "name": "price", "description": "a price", "tags": ["price"]}]}
def w(**k): open(log, "a").write(json.dumps({"t": round(time.time(), 2), **k}) + "\n")
def view(t):
    now = time.time()
    if t["state"] == "working" and now >= t["ready"]:
        t["state"] = "completed"
    r = {"kind": "task", "id": t["id"], "contextId": t["ctx"], "status": {"state": t["state"]}}
    if t["state"] == "completed":
        r["artifacts"] = [{"artifactId": "a1", "parts": [{"kind": "data", "data": t["answer"]}]}]
    if t["state"] == "input-required":
        r["status"]["message"] = {"kind": "message", "role": "agent", "messageId": "m" + t["id"], "parts": [{"kind": "text", "text": "Which size?"}]}
    return r
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, code, o):
        b = json.dumps(o).encode(); self.send_response(code); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        w(get=self.path)
        if self.path.endswith("agent-card.json") or self.path.endswith("agent.json"): return self.out(200, CARD)
        self.out(404, {})
    def do_POST(self):
        b = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))))
        p = b.get("params", {}); text = " ".join(x.get("text", "") for x in p.get("message", {}).get("parts", []) if x.get("kind") == "text")
        w(method=b["method"], auth=self.headers.get("authorization"), team=self.headers.get("x-team"), text=text[:120], ctx=p.get("message", {}).get("contextId"), task=p.get("message", {}).get("taskId") or p.get("id"))
        def ok(r): self.out(200, {"jsonrpc": "2.0", "id": b["id"], "result": r})
        if b["method"] in ("message/send",):
            n["send"] += 1
            if n["send"] == 1: return self.out(503, {"error": "busy"})
            m = p["message"]
            if m.get("taskId") in tasks:
                t = tasks[m["taskId"]]; t["answer"]["item"] = "Table " + text.strip()[:12]; t["state"] = "working"; t["ready"] = time.time() + 1; return ok(view(t))
            t = {"id": uuid.uuid4().hex[:8], "ctx": m.get("contextId") or uuid.uuid4().hex[:8], "state": "working", "ready": time.time() + 3, "answer": {"item": "Oak table", "euros": 90}}
            if "size" in text.lower() and "ask" in text.lower(): t["state"] = "input-required"
            if "for ever" in text: t["ready"] = time.time() + 999
            tasks[t["id"]] = t; return ok(view(t))
        if b["method"] == "tasks/get": return ok(view(tasks[p["id"]]))
        if b["method"] == "tasks/cancel": tasks[p["id"]]["state"] = "canceled"; return ok(view(tasks[p["id"]]))
        self.out(200, {"jsonrpc": "2.0", "id": b["id"], "error": {"code": -32601, "message": "Method not found"}})
s = ThreadingHTTPServer(("127.0.0.1", port), H)
if tls:
    import ssl
    c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(tls + "/server.pem", tls + "/server.key")
    if len(sys.argv) > 4: c.verify_mode = ssl.CERT_REQUIRED; c.load_verify_locations(tls + "/ca.pem")
    s.socket = c.wrap_socket(s.socket, server_side=True)
s.serve_forever()
