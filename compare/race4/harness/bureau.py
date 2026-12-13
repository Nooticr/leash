"""The credit bureau of race 4: a registry lookup (free) and credit reports
(EUR 25 each), over HTTP, as unreliable as real ones.

    python3 bureau.py PORT LOGFILE

- GET  /companies/{country}/{number}  -> the registry's entry, or 404
- POST /reports {"country": "FR", "number": "812345678"} -> a credit report,
  billed; sent again with the same `Idempotency-Key` header, the same report
  comes back unbilled.
- More than two requests within a second: 429, with Retry-After.
- Some companies' first request: 503, with Retry-After (not billed).
- GET /bill -> what was billed (for the judge).

Every request is a line of LOGFILE.
"""
import json
import os
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DB = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "bureau_db.json")))
lock = threading.Lock()
recent = []
seen_flaky = set()
idem = {}
billed = []


def norm(country, number):
    return f"{country.strip().upper()}/{''.join(c for c in number if c.isalnum()).upper()}"


def find(country, number):
    """The registry key, the country's own prefix on the number or not."""
    k = norm(country, number)
    if k in DB["companies"]:
        return k
    c = country.strip().upper()
    n = k.split("/", 1)[1]
    if n.startswith(c) and f"{c}/{n[len(c):]}" in DB["companies"]:
        return f"{c}/{n[len(c):]}"
    return None


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, code, body, extra=None, note=None):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)
        line = {"at": time.time(), "method": self.command, "path": self.path, "status": code}
        line.update(note or {})
        with lock, open(LOG, "a") as f:
            f.write(json.dumps(line) + "\n")

    def busy(self):
        now = time.time()
        with lock:
            while recent and recent[0] < now - 1.0:
                recent.pop(0)
            if len(recent) >= 2:
                return True
            recent.append(now)
        return False

    def flaky(self, what):
        with lock:
            if what in seen_flaky:
                return False
            seen_flaky.add(what)
            return True

    def do_GET(self):
        if self.path == "/bill":
            with lock:
                body = {"reports": list(billed), "eur": f"{25 * len(billed)}.00"}
            return self.reply(200, body)
        if self.busy():
            return self.reply(429, {"error": "rate_limited", "message": "at most 2 requests a second"},
                              {"Retry-After": "1"})
        parts = self.path.strip("/").split("/")
        if len(parts) != 3 or parts[0] != "companies":
            return self.reply(404, {"error": "no such endpoint"})
        k = find(parts[1], parts[2])
        if k is None:
            return self.reply(404, {"error": "not_found", "message": "no company with this number in this country"})
        c = DB["companies"][k]
        if c["flaky"] and self.flaky("registry " + k):
            return self.reply(503, {"error": "unavailable", "message": "registry temporarily unavailable"},
                              {"Retry-After": "2"})
        country, number = k.split("/", 1)
        return self.reply(200, {"country": country, "number": number, "name": c["name"],
                                "registered_on": c["registered_on"], "status": c["status"]})

    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("content-length") or 0))
        if self.path != "/reports":
            return self.reply(404, {"error": "no such endpoint"})
        if self.busy():
            return self.reply(429, {"error": "rate_limited", "message": "at most 2 requests a second"},
                              {"Retry-After": "1"})
        try:
            body = json.loads(raw)
            k = find(str(body["country"]), str(body["number"]))
        except (ValueError, KeyError, TypeError):
            return self.reply(400, {"error": "bad_request", "message": "send {\"country\": ..., \"number\": ...}"})
        if k is None:
            return self.reply(404, {"error": "not_found", "message": "no company with this number in this country"})
        r = DB["reports"][k]
        if r["flaky"] and self.flaky("report " + k):
            return self.reply(503, {"error": "unavailable", "message": "report service busy, try again"},
                              {"Retry-After": "2"})
        key = self.headers.get("Idempotency-Key")
        with lock:
            again = idem.get(key) if key else None
            if again is None:
                n = len(billed) + 1
                billed.append(k)
        if again is not None:
            return self.reply(200, again, note={"company": k, "billed": False, "idempotency_key": key})
        country, number = k.split("/", 1)
        report = {"report_id": f"CR-2027-{n:04d}", "issued": "2027-06-14",
                  "company": {"country": country, "number": number, "name": DB["companies"][k]["name"]},
                  "score": r["score"], "defaults": r["defaults"],
                  "monthly_debt_service_eur": r["eds"], "price_eur": "25.00"}
        if key:
            with lock:
                idem[key] = report
        return self.reply(200, report, note={"company": k, "billed": True, "idempotency_key": key})


if __name__ == "__main__":
    LOG = sys.argv[2]
    ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
