# A stand-in for OCI's agent endpoint: checks OCI's HTTP signature (RSA-SHA256) with openssl. oci.py PORT PUB.pem LOG
import sys, json, re, base64, hashlib, subprocess, tempfile, os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
port, pub, log = int(sys.argv[1]), sys.argv[2], sys.argv[3]
def check(h, method, path, body):
    a = h.get("authorization", "")
    f = dict(re.findall(r'(\w+)="([^"]*)"', a))
    if not a.startswith("Signature") or "signature" not in f: return "no signature"
    if f.get("algorithm") != "rsa-sha256" or f["keyId"].count("/") != 2: return "algorithm or keyId"
    need = {"(request-target)", "host", "x-content-sha256", "content-type", "content-length"}; names = f["headers"].split()
    if not need <= set(names) or not {"date", "x-date"} & set(names): return "headers signed: " + f["headers"]
    if h["x-content-sha256"] != base64.b64encode(hashlib.sha256(body).digest()).decode(): return "digest of the body"
    s = "\n".join(f"{n}: " + (f"{method.lower()} {path}" if n == "(request-target)" else h[n]) for n in names)
    with tempfile.TemporaryDirectory() as d:
        open(d + "/s", "w").write(s); open(d + "/g", "wb").write(base64.b64decode(f["signature"]))
        r = subprocess.run(["openssl", "dgst", "-sha256", "-verify", pub, "-signature", d + "/g", d + "/s"], capture_output=True, text=True)
    return None if r.returncode == 0 else "signature: " + r.stdout + s
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        b = self.rfile.read(int(self.headers.get("content-length", 0))); e = check(self.headers, "POST", self.path, b)
        open(log, "a").write(json.dumps({"path": self.path, "body": b.decode(), "refused": e}) + "\n")
        o = json.dumps({"code": "NotAuthenticated", "message": e} if e else {"message": {"role": "AGENT", "content": {"text": "You said: " + json.loads(b)["userMessage"]}}, "sessionId": "s1"}).encode()
        self.send_response(401 if e else 200); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(o))); self.end_headers(); self.wfile.write(o)
ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
