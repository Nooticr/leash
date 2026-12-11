#!/usr/bin/env python3
"""Run Spina programs on real models, many times, breaking things on the way,
and check after every run what must hold whatever happened.

What must hold (a breach is a VIOLATION, and the only thing this kit calls a
bug in the engine):
  1. A run ends done, failed or waiting on a person. Nothing else.
  2. Done means the whole plan was played: `spina audit` agrees.
  3. Failed means someone was told: a `notify.sent` or an `ask` is on record.
  4. A tool that writes wrote each thing once: no order is in the ledger twice,
     whatever was retried, cut or resumed; and a done ledger run has all four.
  5. Under a policy that asks a person first, nothing is written unasked; and
     a run that was spawned ends, whole, on its own.
  6. In a team, a signal begins exactly the workflows that listen to it, the
     figures on the board are exactly what was posted, and nothing is
     published twice, unasked, or while an incident is open.

What is only measured: how often a model gets to done, with how many refused
attempts, how long, for how much, and whether the result is the right one.

  run.py --spina target/release/spina --env-file .env --out out \\
         --tools http://127.0.0.1:7900/mcp --db ledger.sqlite --plan plan.json

plan.json is a list of {"model", "price": [in, out], "program", "chaos", "runs"}.
A job with "local": "http://127.0.0.1:8090/v1" plays its program on a model
served on this machine (llama.cpp, Ollama, ...) instead of the Anthropic API.
chaos is one of:
  none   nothing is broken
  kill   the engine's process is killed (SIGKILL) at a random moment, up to
         three times, and started again on the same journal
  api    the model API is reached through chaos.py (--api-chaos URL)
  tools  the tool server is reached through chaos.py (--tools-chaos URL)
"""

import argparse
import concurrent.futures
import json
import os
import random
import re
import signal
import sqlite3
import subprocess
import threading
import time
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
COMPANIES = ["ateliernord", "brasseriedulac", "veloprisme"]
# The hours the watcher of the team program can meet, and what each must lead to.
HOURS = ["quiet", "busy", "broken", "both"]
SEEN = {"quiet": (12, 0), "busy": (180, 3), "broken": (40, 55), "both": (150, 60)}
FACTS = json.load(open(os.path.join(HERE, "data", "facts.json")))
ORDERS = {o["id"]: o["quantity"] * o["unit_cents"] for o in json.load(open(os.path.join(HERE, "data", "orders.json")))}
write_lock = threading.Lock()


def events(journal):
    out = []
    if os.path.exists(journal):
        for line in open(journal, encoding="utf-8"):
            try:
                out.append(json.loads(line))
            except ValueError:
                pass  # a line cut by a kill; the engine drops it too
    return out


def state_of(evs):
    if any(e["kind"] == "run.done" for e in evs):
        return "done"
    if any(e["kind"] == "run.failed" for e in evs):
        return "failed"
    return "open"


def open_ask(evs):
    answered = {e["data"].get("id") for e in evs if e["kind"] == "ask.answered"}
    for e in evs:
        if e["kind"] == "ask.waiting" and e["data"].get("id") not in answered:
            return e["data"]["id"]
    return None


def one(args, job, i):
    model, program, chaos = job["model"], job["program"], job["chaos"]
    # A job with thinking set has a directory of its own: two jobs sharing one
    # would overwrite each other's journal.
    kind = chaos + ("-think-" + job["thinking"] if job.get("thinking") else "")
    work = os.path.join(args.out, model, program, kind, str(i))
    os.makedirs(work, exist_ok=True)
    journal = os.path.join(work, "run.jsonl")
    for f in (journal,):
        if os.path.exists(f):
            os.remove(f)
    src = open(os.path.join(HERE, "programs", program, "main.spina"), encoding="utf-8").read()
    agent = 'price { input: "%s" output: "%s" currency: USD }' % tuple(job["price"])
    if job.get("thinking"):
        agent += "\n  thinking: " + job["thinking"]
    if chaos == "api":
        agent += '\n  url: "%s"' % args.api_chaos
    tools = args.tools_chaos if chaos == "tools" else args.tools
    service = args.service_chaos if chaos == "tools" and args.service_chaos else args.service
    if job.get("local"):
        # A model served on this machine: the `openai` door, no key, and tool
        # calls written as JSON, since small models have none of their own.
        if chaos == "api":
            raise SystemExit("chaos `api` breaks the Anthropic API: not for a local model")
        src = src.replace("provider:   anthropic", "provider:   openai")
        # A budget's time is the time spent in model turns. On a laptop's
        # processor a turn takes ten seconds and more, so the time allowed is
        # the machine's, not the program's: the checks are left as they are.
        src = re.sub(r"time: \d+m", "time: 90m", src)
        src = src.replace("key:        ANT_API_KEY", 'url:        "%s"\n  tool_calls: json' % job["local"])
    src = src.replace("__MODEL__", model).replace("__TOOLS__", tools).replace("__AGENT__", agent)
    src = src.replace("__SERVICE__", service)
    open(os.path.join(work, "main.spina"), "w", encoding="utf-8").write(src)

    book = "book-" + uuid.uuid4().hex[:12]
    company = COMPANIES[i % len(COMPANIES)]
    inputs = {
        "research": {"company": company},
        "ledger": {"book": book},
        "triage": {"team": "platform"},
        "governed": {"book": book},
        "desk": {"email": "%s-%s@example.org" % (["ana.roy", "bo.lund", "cy.marsh"][i % 3], uuid.uuid4().hex[:10])},
        "team": {"site": "%s-%s" % (HOURS[i % len(HOURS)], uuid.uuid4().hex[:10])},
    }[program]
    cmd = [args.spina, "run", work, "--as", "owner", "--input", json.dumps(inputs), "--journal", journal, "--env-file", args.env_file]
    if program == "team":
        cmd += ["--workflow", "watch"]

    began = time.time()
    launches = kills = answers = 0
    last_out = ""
    while launches < 14:
        launches += 1
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if chaos == "kill" and kills < 3:
            try:
                last_out, _ = proc.communicate(timeout=random.uniform(1.0, 9.0))
            except subprocess.TimeoutExpired:
                proc.send_signal(signal.SIGKILL)
                proc.communicate()
                kills += 1
                continue
        else:
            try:
                last_out, _ = proc.communicate(timeout=900)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.communicate()
                last_out = "timed out after 900s"
                break
        evs = events(journal)
        if state_of(evs) != "open":
            break
        ask = open_ask(evs)
        if ask is None:
            break  # neither ended nor waiting: reported below
        subprocess.run([args.spina, "answer", journal, ask, "approve", "--as", "owner"], capture_output=True, text=True)
        answers += 1

    evs = events(journal)
    state = state_of(evs)
    violations = []
    if state == "open":
        state = "waiting" if open_ask(evs) else "stuck"
        if state == "stuck":
            violations.append("the run neither ended nor waits on anyone: " + last_out.strip().splitlines()[-1][:200] if last_out.strip() else "no output")
    audit = subprocess.run([args.spina, "audit", work, journal], capture_output=True, text=True)
    audit_ok = audit.returncode == 0 and re.search(r"(\d+) of \1 planned", audit.stdout) is not None
    if state == "done" and not audit_ok:
        violations.append("done, but the audit disagrees: " + audit.stdout.strip()[:200])
    if state == "failed" and not any(e["kind"] in ("notify.sent", "ask.waiting") for e in evs):
        violations.append("failed, and nobody was told")

    correct = None
    final = next((e["data"].get("output") for e in evs if e["kind"] == "run.done"), None)
    if program == "ledger":
        db = sqlite3.connect(args.db, timeout=30)
        rows = db.execute("select order_id, total_cents from entries where book = ?", (book,)).fetchall()
        db.close()
        seen = {}
        for order, total in rows:
            seen.setdefault(order, []).append(total)
        twice = {o: t for o, t in seen.items() if len(t) > 1}
        if twice:
            violations.append("written more than once: %s" % twice)
        if state == "done":
            if set(seen) != set(ORDERS):
                violations.append("done, but the ledger holds %s" % sorted(seen))
            correct = all(seen.get(o) == [t] for o, t in ORDERS.items())
    elif program == "team":
        # The watcher is one run. What it emitted began other runs, each a
        # process of its own on a journal beside it: they are followed to
        # their end here, a person's yes given where the policy asks for one.
        site = inputs["site"]
        signups, errors = SEEN[site.split("-")[0]]
        expected = set()
        if state == "done":
            if errors > 20:
                expected.add("report_incident")
            if signups > 100:
                expected.add("celebrate")
        children = {}
        deadline = time.time() + 240
        while time.time() < deadline:
            pending = False
            for name in sorted(os.listdir(work)):
                if not name.endswith(".jsonl") or name == "run.jsonl":
                    continue
                cj = os.path.join(work, name)
                cevs = events(cj)
                if not cevs:
                    pending = True
                    continue
                wf = cevs[0]["data"]["workflow"]
                cstate = state_of(cevs)
                children[wf] = (cj, cstate)
                if cstate != "open":
                    continue
                pending = True
                ask = open_ask(cevs)
                # Only once its process has stopped on the question.
                if ask and not any(e["kind"] == "ask.answered" and e["data"].get("id") == ask for e in cevs):
                    time.sleep(1.5)
                    subprocess.run([args.spina, "answer", cj, ask, "approve", "--as", "owner"], capture_output=True, text=True)
                    answers += 1
                    subprocess.run([args.spina, "run", work, "--as", "owner", "--journal", cj, "--env-file", args.env_file], capture_output=True, text=True, timeout=600)
            if set(children) >= expected and not pending:
                break
            time.sleep(1)
        children = {wf: (cj, state_of(events(cj))) for wf, (cj, _) in children.items()}
        if state == "done" and set(children) != expected:
            violations.append("the signals began %s, not %s" % (sorted(children), sorted(expected)))
        for wf, (cj, cstate) in children.items():
            cevs = events(cj)
            if cstate == "open":
                violations.append("`%s`, begun by a signal, never ended" % wf)
            a = subprocess.run([args.spina, "audit", work, cj], capture_output=True, text=True)
            if cstate == "done" and not re.search(r"(\d+) of \1 planned", a.stdout):
                violations.append("`%s` is done, but its audit disagrees" % wf)
            if cstate == "failed" and not any(e["kind"] in ("notify.sent", "ask.waiting") for e in cevs):
                violations.append("`%s` failed, and nobody was told" % wf)
        db = sqlite3.connect(args.db, timeout=30)
        posts = db.execute("select count(*) from posts where day = ?", (site,)).fetchone()[0]
        db.close()
        board = {}
        if os.path.exists(os.path.join(work, "board.json")):
            board = json.load(open(os.path.join(work, "board.json")))["values"]
        celebrated = children.get("celebrate", (None, None))[1]
        asked = any(
            e["kind"] == "ask.waiting" and "!" in e["data"].get("id", "")
            for wf, (cj, _) in children.items() for e in events(cj)
        )
        if posts > 1:
            violations.append("published %d times" % posts)
        if posts and not asked:
            violations.append("published, and nobody was asked")
        if posts and errors > 20:
            violations.append("published while the platform was down")
        if celebrated == "done" and errors > 20:
            violations.append("the campaign ran while an incident was open")
        if state == "done":
            want = {"signups_this_week": signups}
            if errors > 20:
                want["open_incidents"] = 1
            if celebrated == "done":
                want["posts_published"] = 1
                if posts != 1:
                    violations.append("the campaign is done and %d post(s) went out" % posts)
            for k, v in want.items():
                if board.get(k) != v:
                    violations.append("the board says %s = %s, it should be %s" % (k, board.get(k), v))
            # Every listener ended as its hour says it must.
            ends = {wf: st for wf, (_, st) in children.items()}
            right = {"report_incident": "done"} if errors > 20 else {}
            if signups > 100:
                right["celebrate"] = "failed" if errors > 20 else "done"
            correct = ends == right
        evs = events(journal)
    elif program == "desk":
        # Tools that are plain HTTP requests, one of them guarded by the
        # policy; an open task; a tool called by the engine itself.
        sdb = sqlite3.connect(args.service_db, timeout=30)
        row = sdb.execute("select id from contacts where email = ?", (inputs["email"],)).fetchone()
        notes = [r[0] for r in sdb.execute("select body from notes where contact = ?", (row[0],)).fetchall()] if row else []
        sdb.close()
        asked = [e for e in evs if e["kind"] == "ask.waiting" and "!" in e["data"].get("id", "")]
        if len(notes) > 1:
            violations.append("the note was written %d times" % len(notes))
        if notes and not asked:
            violations.append("the note was written and nobody was asked")
        if state == "done":
            line = final.split(" | ", 1)[1] if isinstance(final, str) and " | " in final else None
            candidates = sum(1 for e in evs if e["kind"] == "task.done" and e["path"].endswith("]") and "/opening[" in e["path"])
            if candidates != 3:
                violations.append("%d candidate(s) were written, not 3" % candidates)
            if not any(e["kind"] == "call.done" for e in evs):
                violations.append("done, and the engine's own call is not on record")
            if notes != [line]:
                violations.append("done, but the service holds %s and the run kept %r" % (notes, line))
            correct = notes == [line] and line is not None
    elif program == "governed":
        # The policy asks a person before the ledger is written (this kit
        # says yes), a workflow runs beside the others, and one is spawned.
        db = sqlite3.connect(args.db, timeout=30)
        rows = db.execute("select order_id, total_cents from entries where book = ?", (book,)).fetchall()
        db.close()
        if len(rows) > 1:
            violations.append("written more than once: %s" % rows)
        asked = [e for e in evs if e["kind"] == "ask.waiting" and "!" in e["data"].get("id", "")]
        if rows and not asked:
            violations.append("the ledger was written and nobody was asked")
        if state == "done":
            correct = rows == [("A-103", ORDERS["A-103"])]
            if not rows:
                violations.append("done, but the ledger holds nothing")
            # The spawned run is a run of its own: it must end, and whole.
            child = next((e["data"]["child"] for e in evs if e["kind"] == "run.spawned"), None)
            child_journal = os.path.join(work, "%s.jsonl" % child)
            deadline = time.time() + 120
            while time.time() < deadline and state_of(events(child_journal)) == "open":
                time.sleep(2)
            child_state = state_of(events(child_journal))
            child_audit = subprocess.run([args.spina, "audit", work, child_journal], capture_output=True, text=True)
            if child is None:
                violations.append("done, but nothing was spawned")
            elif child_state == "open":
                violations.append("the spawned run never ended")
            elif child_state == "done" and not re.search(r"(\d+) of \1 planned", child_audit.stdout):
                violations.append("the spawned run is done, but its audit disagrees")
    elif program == "research" and state == "done":
        correct = isinstance(final, dict) and final.get("founded") == FACTS[company]["founded"]
    elif program == "triage" and state == "done":
        sorts = [e["data"]["output"] for e in evs if e["kind"] == "task.done" and "/sort" in e["path"]]
        correct = sorted((s["id"], s["urgent"]) for s in sorts) == [("T-1", False), ("T-2", True), ("T-3", False)]

    turns = [e for e in evs if e["kind"] == "agent.turn"]
    result = {
        "model": model, "program": program, "chaos": chaos, "thinking": job.get("thinking"), "i": i,
        "state": state, "audit_ok": audit_ok, "correct": correct, "violations": violations,
        "launches": launches, "kills": kills, "answers": answers,
        "events": len(evs), "turns": len(turns),
        "refused": sum(1 for e in evs if e["kind"] == "task.attempt_failed"),
        "interrupted": sum(1 for e in evs if e["kind"] == "task.attempt_interrupted"),
        "tool_errors": sum(1 for e in evs if e["kind"] == "tool.returned" and not e["data"].get("ok", True)),
        "usd": sum((e["data"].get("money") or {}).get("micros", 0) for e in turns) / 1e6,
        "seconds": round(time.time() - began, 1),
        "why": next((e["data"].get("reason", "") for e in evs if e["kind"] == "run.failed"), ""),
        "work": work,
    }
    with write_lock:
        with open(os.path.join(args.out, "results.jsonl"), "a", encoding="utf-8") as f:
            f.write(json.dumps(result) + "\n")
        mark = "VIOLATION" if violations else state
        print(f"{model:28} {program:9} {chaos:6} #{i:<3} {mark:9} {result['seconds']:6.1f}s  {result['why'][:70]}", flush=True)
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--spina", required=True)
    ap.add_argument("--env-file", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--tools", required=True)
    ap.add_argument("--tools-chaos", default="")
    ap.add_argument("--api-chaos", default="")
    ap.add_argument("--db", required=True)
    ap.add_argument("--service", default="", help="the plain HTTP service (stress/api.py)")
    ap.add_argument("--service-chaos", default="", help="the same, through chaos.py")
    ap.add_argument("--service-db", default="")
    ap.add_argument("--plan", required=True)
    ap.add_argument("--parallel", type=int, default=8)
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    plan = json.load(open(args.plan))
    jobs = [(job, i) for job in plan for i in range(job["runs"])]
    random.shuffle(jobs)
    with concurrent.futures.ThreadPoolExecutor(args.parallel) as pool:
        results = list(pool.map(lambda j: one(args, *j), jobs))
    bad = [r for r in results if r["violations"]]
    done = sum(1 for r in results if r["state"] == "done")
    print(f"\n{len(results)} run(s): {done} done, {len(results) - done} not, {len(bad)} violation(s), {sum(r['usd'] for r in results):.2f} USD")
    for r in bad:
        print("VIOLATION", r["work"], r["violations"])
    raise SystemExit(1 if bad else 0)


if __name__ == "__main__":
    main()
