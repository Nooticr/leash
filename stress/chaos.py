"""A proxy that breaks things on purpose, to stand between Spina and the model
API, or between Spina and the tool server.

  chaos.py LISTEN_PORT TARGET_URL RATE

With probability RATE a request meets one of four faults, in turn:
  refuse   answered 503 before it is passed on
  drop     the connection is closed before it is passed on
  lost     passed on and DONE by the target, then the answer is thrown away
           and the connection closed (the dangerous one for a tool that writes)
  slow     passed on after a 3 second wait
What it did is appended to chaos-PORT.log beside the caller's working directory.
"""

import itertools
import random
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import httpx

PORT, TARGET, RATE = int(sys.argv[1]), sys.argv[2].rstrip("/"), float(sys.argv[3])
FAULTS = itertools.cycle(["refuse", "lost", "drop", "slow"])
lock = threading.Lock()
client = httpx.Client(timeout=300)
log = open(f"chaos-{PORT}.log", "a", buffering=1)
HOP = {"connection", "transfer-encoding", "content-length", "content-encoding", "host", "accept-encoding"}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def cut(self):
        self.close_connection = True
        try:
            self.connection.shutdown(2)
        except OSError:
            pass

    def do_GET(self):
        self.do_POST()

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        fault = None
        if random.random() < RATE:
            with lock:
                fault = next(FAULTS)
        log.write(f"{time.time():.1f} {self.path} {fault or 'pass'}\n")
        if fault == "refuse":
            self.send_response(503)
            self.send_header("content-length", "0")
            self.end_headers()
            return
        if fault == "drop":
            return self.cut()
        if fault == "slow":
            time.sleep(3)
        headers = {k: v for k, v in self.headers.items() if k.lower() not in HOP}
        try:
            r = client.request(self.command, TARGET + self.path, content=body, headers=headers)
        except httpx.HTTPError as e:
            self.send_response(502)
            msg = str(e).encode()
            self.send_header("content-length", str(len(msg)))
            self.end_headers()
            self.wfile.write(msg)
            return
        if fault == "lost":
            return self.cut()
        self.send_response(r.status_code)
        for k, v in r.headers.items():
            if k.lower() not in HOP:
                self.send_header(k, v)
        self.send_header("content-length", str(len(r.content)))
        self.end_headers()
        self.wfile.write(r.content)


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
