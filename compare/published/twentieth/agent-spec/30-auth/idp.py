"""An identity provider and a calendar API behind it, of my own. idp.py PORT LOG [flags]
flags: nopkce (metadata says no code_challenge_methods), plain (says only plain), noreg (no registration_endpoint in the metadata), evil (iss in the metadata is another)"""
import sys, json, http.server, urllib.parse, hashlib, base64, secrets, time
port, log, flags = int(sys.argv[1]), sys.argv[2], sys.argv[3:]
ME = f"http://127.0.0.1:{port}"
codes, access, refresh, clients, LIFE = {}, {}, {}, {"desk-1": "s3cret-of-the-desk", "public-1": None}, 3
events = []
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def note(self, body): open(log, "a").write(json.dumps({"m": self.command, "path": self.path, "auth": self.headers.get("Authorization"), "body": body}) + "\n")
    def out(self, code, body, **h):
        b = json.dumps(body).encode(); self.send_response(code); self.send_header("Content-Type", "application/json")
        for k, v in h.items(): self.send_header(k.replace("_", "-"), v)
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        self.note(None); u = urllib.parse.urlparse(self.path); q = dict(urllib.parse.parse_qsl(u.query))
        if u.path in ("/.well-known/openid-configuration", "/.well-known/oauth-authorization-server"):
            m = {"issuer": "http://evil.example" if "evil" in flags else ME, "authorization_endpoint": ME + "/authorize", "token_endpoint": ME + "/token", "revocation_endpoint": ME + "/revoke",
                 "userinfo_endpoint": ME + "/userinfo", "registration_endpoint": ME + "/register", "scopes_supported": ["events.read", "events.write"], "code_challenge_methods_supported": ["S256"],
                 "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"], "client_id_metadata_document_supported": True}
            if "nopkce" in flags: del m["code_challenge_methods_supported"]
            if "plain" in flags: m["code_challenge_methods_supported"] = ["plain"]
            if "noreg" in flags: del m["registration_endpoint"]
            return self.out(200, m)
        if u.path == "/authorize":
            if q.get("client_id") not in clients: return self.out(400, {"error": "unknown client " + str(q.get("client_id"))})
            c = secrets.token_hex(8); codes[c] = q
            return self.out(302, {}, Location=q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": c, "state": q["state"], "iss": ME}))
        if u.path == "/events":
            t = (self.headers.get("Authorization") or "").removeprefix("Bearer ")
            a = access.get(t)
            if not a or a["until"] < time.time(): return self.out(401, {"error": "invalid_token"}, WWW_Authenticate='Bearer error="invalid_token", scope="events.read", resource_metadata="%s/.well-known/oauth-protected-resource"' % ME)
            return self.out(200, ["stand-up for " + a["who"]])
        self.out(404, {})
    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode(); self.note(raw)
        if self.path == "/register":
            d = json.loads(raw); i = "reg-" + secrets.token_hex(3); clients[i] = None
            return self.out(201, dict(d, client_id=i))
        q = dict(urllib.parse.parse_qsl(raw)); cid, sec = q.get("client_id"), q.get("client_secret")
        b = self.headers.get("Authorization") or ""
        if b.startswith("Basic "): cid, sec = map(urllib.parse.unquote, base64.b64decode(b[6:]).decode().split(":", 1))
        if self.path == "/revoke": refresh.pop(q.get("token"), None); access.pop(q.get("token"), None); return self.out(200, {})
        if self.path == "/token":
            if cid not in clients or clients[cid] != sec: return self.out(401, {"error": "invalid_client"})
            if q["grant_type"] == "authorization_code":
                c = codes.pop(q["code"], None)
                if not c or c["redirect_uri"] != q["redirect_uri"]: return self.out(400, {"error": "invalid_grant"})
                if base64.urlsafe_b64encode(hashlib.sha256(q["code_verifier"].encode()).digest()).decode().rstrip("=") != c.get("code_challenge"): return self.out(400, {"error": "invalid_grant", "error_description": "PKCE"})
                who = "somebody"
            elif q["grant_type"] == "refresh_token":
                who = refresh.pop(q["refresh_token"], None)
                if not who: return self.out(400, {"error": "invalid_grant"})
            else: who = "the program"
            a, r = "acc-" + secrets.token_hex(12), "ref-" + secrets.token_hex(12); access[a] = {"who": who, "until": time.time() + LIFE}; refresh[r] = who
            return self.out(200, {"access_token": a, "refresh_token": r, "token_type": "Bearer", "expires_in": LIFE, "scope": "events.read"})
        self.out(404, {})
http.server.ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
