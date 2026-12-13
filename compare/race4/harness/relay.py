"""A relay to the Anthropic API for the agents of the race, one port each.

    ANTHROPIC_API_KEY=... python relay.py LOGDIR name:port[:budget_usd[:fail_rate]] ...
    RELAY_KEY_FILE=/path/to/key python relay.py LOGDIR ...

The key stays in this process: an agent is given http://127.0.0.1:<port>
and any key at all. The relay takes only claude-haiku-5-5, no streaming,
refuses once the port's budget is spent, and writes every call to
LOGDIR/<name>.jsonl (tokens, status, time). GET /count gives the number of
calls answered 200 on that port; each line carries a hash of the request,
so a request answered once and sent again shows.

Like the real API on a bad day, a share of the calls (fail_rate, 0.10 by
default) is answered 529 overloaded or 500 without reaching the model, and
not billed.

Cached input is priced as the API bills it on claude-haiku-5-5: a read at a
tenth of an input token, a write at 1.25 times. With RELAY_CAPTURE=DIR set,
each request body answered 200 is also written to DIR (the key is never in a
body: the relay adds it as a header).
"""
import hashlib
import json
import os
import random
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import httpx

# The key from the environment, or from the file RELAY_KEY_FILE names (so
# that batch.py can start a relay of its own without ever holding the key).
KEY = os.environ.pop("ANTHROPIC_API_KEY", None) or open(os.environ["RELAY_KEY_FILE"]).read().strip()
UP = "https://api.anthropic.com"
client = httpx.Client(timeout=600)


def serve(logdir, name, port, budget, fail):
    rnd = random.Random()
    # `since` changes when the relay is started again: a run that saw it
    # change lost calls it cannot account for.
    state = {"spent": 0.0, "ok": 0, "since": time.time()}
    lock = threading.Lock()
    log = os.path.join(logdir, f"{name}.jsonl")

    class H(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def reply(self, code, body, ctype="application/json"):
            data = body if isinstance(body, bytes) else json.dumps(body).encode()
            self.send_response(code)
            self.send_header("content-type", ctype)
            self.send_header("content-length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path == "/count":
                return self.reply(200, {"ok": state["ok"], "spent": round(state["spent"], 4), "since": state["since"]})
            self.reply(404, {"error": "not here"})

        def do_POST(self):
            raw = self.rfile.read(int(self.headers.get("content-length", 0)))
            try:
                body = json.loads(raw)
            except json.JSONDecodeError:
                return self.reply(400, {"type": "error", "error": {"type": "invalid_request_error", "message": "not JSON"}})
            if self.path.startswith("/v1/messages") and not self.path.startswith("/v1/messages/count_tokens"):
                if body.get("model") != "claude-haiku-5-5":
                    return self.reply(400, {"type": "error", "error": {"type": "invalid_request_error",
                                      "message": "this relay serves claude-haiku-5-5 only"}})
                if body.get("stream"):
                    return self.reply(400, {"type": "error", "error": {"type": "invalid_request_error",
                                      "message": "this relay does not stream: ask without stream"}})
            with lock:
                if state["spent"] >= budget:
                    return self.reply(429, {"type": "error", "error": {"type": "rate_limit_error",
                                      "message": f"the budget of ${budget} for {name} is spent"}})
            if self.path.startswith("/v1/messages") and "count_tokens" not in self.path:
                roll = rnd.random()
                if roll < fail:
                    code, kind = (529, "overloaded_error") if roll < fail * 0.75 else (500, "api_error")
                    with lock, open(log, "a") as f:
                        f.write(json.dumps({"at": time.time(), "seconds": 0, "path": self.path, "status": code,
                                            "hash": hashlib.sha256(raw).hexdigest()[:16], "injected": True}) + "\n")
                    return self.reply(code, {"type": "error", "error": {"type": kind,
                                      "message": "Overloaded" if code == 529 else "Internal server error"}})
            headers = {"x-api-key": KEY, "content-type": "application/json",
                       "anthropic-version": self.headers.get("anthropic-version", "2023-06-01")}
            if self.headers.get("anthropic-beta"):
                headers["anthropic-beta"] = self.headers["anthropic-beta"]
            began = time.time()
            try:
                r = client.post(UP + self.path, content=raw, headers=headers)
            except httpx.HTTPError as e:
                return self.reply(502, {"type": "error", "error": {"type": "api_error", "message": f"relay: {e}"}})
            # The same request sent again after it was answered is a finished
            # call paid twice (what a resumed run must not do).
            line = {"at": began, "seconds": round(time.time() - began, 2), "path": self.path, "status": r.status_code,
                    "hash": hashlib.sha256(raw).hexdigest()[:16]}
            if r.status_code == 200 and self.path.startswith("/v1/messages") and "count_tokens" not in self.path:
                u = r.json().get("usage", {})
                read, wrote = u.get("cache_read_input_tokens") or 0, u.get("cache_creation_input_tokens") or 0
                cost = (u.get("input_tokens", 0) + read * 0.1 + wrote * 1.25) * 0.10e-6 + u.get("output_tokens", 0) * 0.50e-6
                line.update(input_tokens=u.get("input_tokens", 0), output_tokens=u.get("output_tokens", 0), usd=cost)
                if read or wrote:
                    line.update(cache_read=read, cache_write=wrote)
                if os.environ.get("RELAY_CAPTURE"):
                    os.makedirs(os.environ["RELAY_CAPTURE"], exist_ok=True)
                    with open(os.path.join(os.environ["RELAY_CAPTURE"], f"{began:.6f}-{name}.json"), "w") as f:
                        json.dump({"request": body, "usage": u}, f)
                with lock:
                    state["spent"] += cost
                    state["ok"] += 1
            with lock, open(log, "a") as f:
                f.write(json.dumps(line) + "\n")
            self.reply(r.status_code, r.content, r.headers.get("content-type", "application/json"))

    ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()


if __name__ == "__main__":
    logdir = sys.argv[1]
    os.makedirs(logdir, exist_ok=True)
    for spec in sys.argv[2:]:
        name, port, *b = spec.split(":")
        budget = float(b[0]) if b else 1.5
        fail = float(b[1]) if len(b) > 1 else 0.10
        threading.Thread(target=serve, args=(logdir, name, int(port), budget, fail), daemon=True).start()
    print("relaying", sys.argv[2:], flush=True)
    while True:
        time.sleep(3600)
