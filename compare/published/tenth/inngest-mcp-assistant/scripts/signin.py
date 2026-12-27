"""What the engine does not do of a sign-in in a browser: it posts no form, it writes all it is answered on its journal,
and it does not keep a refresh token that was changed for a new one. The tokens are in files of NOTION_STORE.

  signin.py link <state>                  registers this application if it is not yet, prints the sign-in link
  signin.py keep <tenant> <state> <code>  trades the code for the person's tokens and keeps them; prints "kept"
  signin.py fresh <tenant>                makes the person's token the key of their tenant; prints "ok", or "none"
  signin.py drop <tenant>                 forgets them; prints "dropped"
"""
import base64, hashlib, hmac, json, os, sys, time, urllib.error, urllib.parse, urllib.request

E = os.environ
AUTH, HERE, BACK, STORE = E["NOTION_AUTH_URL"], E["LEASH_URL"], E["NOTION_REDIRECT_URL"], E["NOTION_STORE"]
FORM = "application/x-www-form-urlencoded"


def ask(method, url, body, kind="application/json", **more):
    data = json.dumps(body) if kind != FORM else urllib.parse.urlencode(body)
    head = {"content-type": kind, "accept": "application/json, text/event-stream", **more}
    with urllib.request.urlopen(urllib.request.Request(url, data.encode(), head, method=method), timeout=30) as r:
        return json.load(r)


def path(name): return os.path.join(STORE, os.path.basename(name) + ".json")


def load(name):
    try:
        with open(path(name)) as f: return json.load(f)
    except FileNotFoundError: return None


def save(name, value):
    os.makedirs(STORE, mode=0o700, exist_ok=True)
    with open(os.open(path(name) + ".new", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f: json.dump(value, f)
    os.replace(path(name) + ".new", path(name))


def client():
    app = load("client")
    if not app:
        app = ask("POST", AUTH + "/register", {"client_name": "Assistant", "redirect_uris": [BACK],
                  "grant_types": ["authorization_code", "refresh_token"], "token_endpoint_auth_method": "none"})
        save("client", app)
    return app["client_id"]


def token(tenant, **form):
    got = ask("POST", AUTH + "/token", {"client_id": client(), **form}, FORM)
    save(tenant, {"access": got["access_token"], "refresh": got.get("refresh_token") or form.get("refresh_token"),
                  "until": time.time() + got.get("expires_in", 3600)})


def key(tenant, value):
    ask("PUT", f"{HERE}/tenants/{tenant}", {"keys": {"NOTION_TOKEN": value}}, authorization="Bearer " + E["LEASH_TOKEN"])


def proof(state):  # the PKCE verifier: made again from the state, so that nothing of it is kept
    return hmac.new(E["LEASH_TOKEN"].encode(), state.encode(), hashlib.sha256).hexdigest()


what, rest = sys.argv[1], sys.argv[2:]
if what == "link":
    challenge = base64.urlsafe_b64encode(hashlib.sha256(proof(rest[0]).encode()).digest()).decode().rstrip("=")
    print(AUTH + "/authorize?" + urllib.parse.urlencode({"response_type": "code", "client_id": client(),
          "redirect_uri": BACK, "state": rest[0], "code_challenge": challenge, "code_challenge_method": "S256"}))
elif what == "keep":
    token(rest[0], grant_type="authorization_code", code=rest[2], redirect_uri=BACK, code_verifier=proof(rest[1]))
    print("kept")
elif what == "fresh":
    mine = load(rest[0])
    if mine and mine["until"] < time.time() + 60:
        try:
            token(rest[0], grant_type="refresh_token", refresh_token=mine["refresh"])
        except urllib.error.HTTPError as e:
            if e.code not in (400, 401): raise          # the sign-in is down: a failure, not a person signed out
            os.remove(path(rest[0]))
        mine = load(rest[0])
    if mine:                                            # taken back in Notion, it is refused before its time
        try:
            ask("POST", E["NOTION_MCP_URL"], {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}, authorization="Bearer " + mine["access"])
        except urllib.error.HTTPError as e:
            if e.code == 401: os.remove(path(rest[0])); mine = None
        except ValueError: pass                         # an answer that comes as a stream is an answer
    if mine: key(rest[0], mine["access"])
    print("ok" if mine else "none")
elif what == "drop":
    if load(rest[0]): os.remove(path(rest[0])); key(rest[0], "")
    print("dropped")
