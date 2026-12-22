"""Plays the support day (race 3) and the loan day (race 4) again, every side
under the same settings, and says what a run costs.

    python3 rerun.py --leash NEW [--before OLD] [--rounds 5] [--budget 2]

`run.sh` beside this file builds what it needs and calls it. The key is read
from LEASH_RACE_KEY or ANT_KEY, or asked for on the terminal, unseen. It stays in this
process: the programs compared are given a relay on 127.0.0.1 and the word
"dummy". Nothing writes it down.

What the relay makes the same for every side:

- `thinking`: off for all, or the model's default for all (`--thinking`).
- where the cache stands: each run's calls begin with a tag of its own (in
  the first tool's description, or in the system text when there is no
  tool), so nothing sent by an earlier run can be read back. "Filled" plays
  a run again under the tag of the one before it.
- no failed call is made up, as the races did: a retry is not what is
  measured here.

A side stops being answered once its share of the budget is spent.
"""
import argparse
import getpass
import hashlib
import importlib.util
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import httpx

HERE = os.path.dirname(os.path.abspath(__file__))
COMPARE = os.path.dirname(HERE)
MODEL = "claude-haiku-5-5"
# Dollars a token: sent afresh, read back, written to the cache, answered.
PRICE = {"input_tokens": 0.10e-6, "cache_read": 0.01e-6, "cache_write": 0.125e-6, "output_tokens": 0.50e-6}
DAYS = {"support": "race3", "loans": "race4"}


class Relay:
    """One port for one side of one day."""

    def __init__(self, a, key, log, budget):
        self.tag, self.spent, self.ok, self.since = "", 0.0, 0, time.time()
        self.log, self.lock = log, threading.Lock()
        open(log, "a").close()
        client = httpx.Client(timeout=600)
        me = self

        class H(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def reply(self, code, data, ctype="application/json"):
                data = data if isinstance(data, bytes) else json.dumps(data).encode()
                try:
                    self.send_response(code)
                    self.send_header("content-type", ctype)
                    self.send_header("content-length", str(len(data)))
                    self.end_headers()
                    self.wfile.write(data)
                except BrokenPipeError:
                    pass

            def refuse(self, code, kind, why):
                self.reply(code, {"type": "error", "error": {"type": kind, "message": why}})

            def do_GET(self):
                self.reply(200, {"ok": me.ok, "spent": me.spent, "since": me.since})

            def do_POST(self):
                raw = self.rfile.read(int(self.headers.get("content-length", 0)))
                body = json.loads(raw)
                if self.path.split("?")[0] != "/v1/messages" or body.get("model") != MODEL or body.get("stream"):
                    return self.refuse(400, "invalid_request_error", f"this relay takes whole answers of {MODEL} only")
                if me.spent >= budget:
                    return self.refuse(400, "invalid_request_error", "the budget of this side is spent")
                headers = {"x-api-key": key, "anthropic-version": "2023-06-01"}
                if self.headers.get("anthropic-beta"):
                    headers["anthropic-beta"] = self.headers["anthropic-beta"]
                began = time.time()
                try:
                    r = client.post(a.upstream + "/v1/messages", json=same(body, a.thinking, me.tag), headers=headers)
                except httpx.HTTPError as e:
                    return self.refuse(502, "api_error", f"relay: {type(e).__name__}")
                line = {"at": began, "seconds": round(time.time() - began, 2), "status": r.status_code, "tag": me.tag,
                        "hash": hashlib.sha256(raw).hexdigest()[:16]}
                if r.status_code == 200:
                    u = r.json().get("usage") or {}
                    n = {"input_tokens": u.get("input_tokens") or 0, "output_tokens": u.get("output_tokens") or 0,
                         "cache_read": u.get("cache_read_input_tokens") or 0,
                         "cache_write": u.get("cache_creation_input_tokens") or 0}
                    line.update(n, usd=sum(n[k] * PRICE[k] for k in n))
                else:
                    line["error"] = r.text[:300]
                with me.lock:
                    me.spent += line.get("usd", 0)
                    me.ok += r.status_code == 200
                    with open(log, "a") as f:
                        f.write(json.dumps(line) + "\n")
                self.reply(r.status_code, r.content, r.headers.get("content-type", "application/json"))

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), H)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


def same(body, thinking, tag):
    """The request, with the settings every side shares."""
    body = dict(body)
    body.pop("thinking", None)
    if thinking == "off":
        body["thinking"] = {"type": "disabled"}
    mark = f"[run {tag}]"
    if body.get("tools"):
        first = dict(body["tools"][0])
        first["description"] = f"{mark} {first.get('description', '')}"
        body["tools"] = [first, *body["tools"][1:]]
    elif isinstance(body.get("system"), list) and body["system"]:
        first = dict(body["system"][0])
        first["text"] = f"{mark} {first['text']}"
        body["system"] = [first, *body["system"][1:]]
    else:
        body["system"] = f"{mark} {body.get('system') or ''}".strip()
    return body


def scorer(day):
    spec = importlib.util.spec_from_file_location(f"score_{day}", os.path.join(COMPARE, DAYS[day], "harness", "score.py"))
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def folder(day, side, leash):
    """The program of a side as the race left it, with this engine in it."""
    kind = "leash" if side.startswith("leash") else side
    to = tempfile.mkdtemp(prefix=f"fair-{day}-{side}-")
    shutil.copytree(os.path.join(COMPARE, DAYS[day], kind), to, dirs_exist_ok=True, symlinks=True)
    if kind == "leash":
        os.makedirs(os.path.join(to, "bin"), exist_ok=True)
        shutil.copy(leash, os.path.join(to, "bin", "leash"))
    return to


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--leash", required=True, help="the leash to measure")
    ap.add_argument("--before", help="an older leash to measure beside it")
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--budget", type=float, default=2.0, help="dollars, for everything")
    ap.add_argument("--thinking", choices=["off", "default"], default="off")
    ap.add_argument("--days", default="support,loans")
    ap.add_argument("--out", default=os.path.join(HERE, "runs"))
    ap.add_argument("--upstream", default="https://api.anthropic.com", help=argparse.SUPPRESS)
    a = ap.parse_args()
    given = [os.environ.pop(name, None) for name in ("LEASH_RACE_KEY", "ANT_KEY")]
    key = next((k for k in given if k), None) or getpass.getpass("Anthropic API key (not shown): ")
    key = key.strip()
    # A question that costs nothing: is the key taken, and the model served?
    r = httpx.post(a.upstream + "/v1/messages/count_tokens", timeout=30,
                   headers={"x-api-key": key, "anthropic-version": "2023-06-01"},
                   json={"model": MODEL, "messages": [{"role": "user", "content": "hello"}]})
    if r.status_code != 200:
        sys.exit(f"the API did not take the key ({r.status_code}): {r.text[:300]}")

    days = a.days.split(",")
    sides = ["leash", "python", "langgraph"] + (["leash-before"] if a.before else [])
    # What is played in a round: a side, and whether the cache is filled.
    # Python and LangGraph ask for no cache, so one start is all they have.
    plays = [("leash", "empty"), ("leash", "filled"), ("python", "empty"), ("langgraph", "empty")]
    plays += [("leash-before", "empty")] if a.before else []
    out = os.path.join(a.out, time.strftime("%Y%m%d-%H%M%S"))
    os.makedirs(out)
    share = a.budget / (len(days) * len(sides))
    relays = {(d, s): Relay(a, key, os.path.join(out, f"relay-{d}-{s}.jsonl"), share) for d in days for s in sides}
    folders = {(d, s): folder(d, s, a.before if s == "leash-before" else a.leash) for d in days for s in sides}
    score = {d: scorer(d) for d in days}
    env = {**os.environ, "NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost",
           "PATH": os.path.dirname(sys.executable) + os.pathsep + os.environ["PATH"]}
    rows = []

    def play(day, side, cache, tag):
        relay = relays[day, side]
        relay.tag, began = tag, time.time()
        p = subprocess.run([sys.executable, os.path.join(COMPARE, DAYS[day], "harness", "judge.py"), folders[day, side],
                            str(relay.port), "--log", relay.log, "--side", side], capture_output=True, text=True, env=env)
        try:
            run = json.loads(p.stdout)
        except ValueError:
            run = {"state": "judge failed", "error": p.stderr[-500:]}
        lines = [x for x in map(json.loads, open(relay.log)) if x["at"] >= began]
        good = [x for x in lines if x["status"] == 200]
        try:
            marks = score[day].marks(run)
        except Exception as e:  # a run with no result has nothing to mark
            marks = {type(e).__name__: False}
        row = {"day": day, "side": side, "cache": cache, "tag": tag, "state": run.get("state"),
               "right": run.get("state") == "done" and all(marks.values()),
               "wrong": [k for k, v in marks.items() if not v], "seconds": run.get("seconds"), "calls": len(good),
               "refused": len(lines) - len(good), **{k: sum(x[k] for x in good) for k in PRICE},
               "usd": sum(x["usd"] for x in good), "why": str(run.get("reason") or run.get("error") or "")[:300]}
        with relay.lock:
            rows.append(row)
        with open(os.path.join(out, "judged.jsonl"), "a") as f:
            f.write(json.dumps({**run, "day": day, "cache": cache, "tag": tag}, ensure_ascii=False) + "\n")
        print(f"{day:8} {side:13} {cache:7} {row['state']}, {'right' if row['right'] else 'WRONG: ' + ', '.join(row['wrong'])}"
              f", {row['calls']} calls, ${row['usd']:.4f} {row['why']}", flush=True)

    try:
        for i in range(a.rounds):
            tags = {(d, s): uuid.uuid4().hex[:8] for d in days for s in sides}
            # The two days side by side; the sides of a day one after the
            # other, a different one first each round.
            first = i % len(plays)
            order = plays[first:] + plays[:first]
            at = order.index(("leash", "filled"))
            if order.index(("leash", "empty")) != at - 1:
                order = [("leash", "empty"), ("leash", "filled")] + [p for p in plays if p[0] != "leash"]
            for side, cache in order:
                with ThreadPoolExecutor(len(days)) as pool:
                    list(pool.map(lambda d: play(d, side, cache, tags[d, side]), days))
    finally:
        for f in folders.values():
            shutil.rmtree(f, ignore_errors=True)
        text = table(rows, plays, days, a)
        with open(os.path.join(out, "summary.md"), "w") as f:
            f.write(text)
        print("\n" + text + f"\nEvery run and call: {out}")


def table(rows, plays, days, a):
    """The mean of each side's runs, and the cheapest and dearest of them."""
    said = f"Thinking {'off' if a.thinking == 'off' else 'as the model has it by default'} for every side, {MODEL}, " \
           f"${sum(r['usd'] for r in rows):.2f} in all.\n\n"
    said += "| day | side | cache at the start | all right | calls | sent afresh | written | read back | answered | $ a run | cheapest to dearest | seconds |\n"
    said += "|" + "---|" * 12 + "\n"
    for d in days:
        for side, cache in plays:
            rs = [r for r in rows if (r["day"], r["side"], r["cache"]) == (d, side, cache)]
            if not rs:
                continue
            m = lambda k: statistics.mean(r[k] or 0 for r in rs)
            usd = [r["usd"] for r in rs]
            said += (f"| {d} | {side} | {cache} | {sum(r['right'] for r in rs)} of {len(rs)} | {m('calls'):.1f} | "
                     f"{m('input_tokens'):,.0f} | {m('cache_write'):,.0f} | {m('cache_read'):,.0f} | {m('output_tokens'):,.0f} | "
                     f"{statistics.mean(usd):.4f} | {min(usd):.4f} to {max(usd):.4f} | {m('seconds'):.0f} |\n")
    refused = sum(r["refused"] for r in rows)
    return said + (f"\n{refused} calls were refused by the API and are not billed.\n" if refused else "")


if __name__ == "__main__":
    main()
