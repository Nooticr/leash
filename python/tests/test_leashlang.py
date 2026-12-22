"""Plays real Leash programs through the package. Needs the `leash` program
(LEASH_BIN, or on the PATH)."""

import http.server
import json
import os
import socket
import subprocess
import tempfile
import textwrap
import threading
import time
import unittest
import urllib.request

import leashlang

PROGRAM = textwrap.dedent(
    """
    use roles { owner }
    type Greeting { text: Text, words: Int }
    workflow main(name: Text = "world") -> Text {
      return "Hello, {name}!"
    }
    workflow asked(name: Text = "world") -> Greeting {
      ask owner -> ok: Approval { label: "Greet them?" show: name }
      let text = "Hello, {name}!"
      return Greeting { text: text, words: text.words }
    }
    workflow broken(n: Int = 0) -> Text {
      ensure n > 0 else "nothing to do"
      return "{n}"
    }
    """
)


def program(src: str = PROGRAM) -> str:
    d = tempfile.mkdtemp(prefix="leashlang-")
    with open(os.path.join(d, "main.leash"), "w") as f:
        f.write(src)
    return d


class Runs(unittest.TestCase):
    def test_a_run_gives_its_result(self):
        r = leashlang.run(program(), "main", inputs={"name": "Ana"}, role="owner")
        self.assertTrue(r.done)
        self.assertEqual(r.result, "Hello, Ana!")

    def test_a_question_is_answered_and_the_run_goes_on(self):
        r = leashlang.run(program(), "asked", inputs={"name": "Ana"}, role="owner")
        self.assertTrue(r.waiting)
        self.assertEqual(len(r.questions), 1)
        q = r.questions[0]
        self.assertEqual(q.choices, ["approve", "reject"])
        self.assertEqual(q.context.get("show"), "Ana")
        r = r.answer(q.id, "approve", role="owner")
        self.assertTrue(r.done, r)
        self.assertEqual(r.result, {"text": "Hello, Ana!", "words": 2})

    def test_a_failure_says_why(self):
        r = leashlang.run(program(), "broken", role="owner")
        self.assertEqual(r.outcome, "failed")
        self.assertIn("nothing to do", r.reason)

    def test_a_program_refused_raises(self):
        with self.assertRaises(leashlang.LeashError):
            leashlang.run(program("workflow main() -> Text { return 3 }\n"), "main")
        self.assertTrue(leashlang.check(program("workflow main() -> Text { return 3 }\n")))
        self.assertEqual(leashlang.check(program()), [])


QUEUED = textwrap.dedent(
    """
    use roles { owner }
    agent writer { provider: http  url: "URL/turn" }
    api mail {
      url: "URL"
      tool send(to: Text, body: Text) -> Text post "/send" "Send an email."
    }
    policy { approve tool_call mail.send by owner queued }
    workflow mails() -> Text {
      agent: writer
      access { run: [owner]  decide: [owner] }
      task ask -> said: Text {
        goal: "Write to Ann, then say so."
        tools: [send]
        ensure said.exists
      }
      return said
    }
    """
)


class Mail(http.server.BaseHTTPRequestHandler):
    """An agent that asks for one mail and hands in, and the service it goes to."""

    sent: list = []

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        if self.path == "/send":
            Mail.sent.append(body)
            answer = "sent"
        elif len(body["messages"]) < 2:
            answer = {"text": "", "calls": [{"name": "send", "args": {"to": "ann@example.com", "body": "Soon"}}]}
        else:
            answer = {"text": "", "calls": [{"name": "submit", "args": {"said": "done"}}]}
        out = json.dumps(answer).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)

    def log_message(self, *_):
        pass


class Edits(unittest.TestCase):
    def test_a_queued_call_of_a_server_is_approved_with_edits(self):
        """`edits` for a call a real `leash serve` queued: refused where the
        tool does not take them, made once as changed, and the server says so."""
        stub = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Mail)
        threading.Thread(target=stub.serve_forever, daemon=True).start()
        self.addCleanup(stub.server_close)
        self.addCleanup(stub.shutdown)
        d = program(QUEUED.replace("URL", f"http://127.0.0.1:{stub.server_port}"))
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        runs = os.path.join(d, "runs")
        env = {k: v for k, v in os.environ.items() if k != "LEASH_TOKEN"}
        served = subprocess.Popen(
            [leashlang.binary(), "serve", d, "--port", str(port), "--runs", runs],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env,
        )
        self.addCleanup(served.wait)
        self.addCleanup(served.kill)
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

        def ask(path, body=None):
            data = None if body is None else json.dumps(body).encode()
            r = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=data)
            return json.loads(opener.open(r, timeout=10).read())

        def until(look, what):
            end = time.time() + 60
            while time.time() < end:
                try:
                    v = look()
                    if v:
                        return v
                except OSError:
                    pass
                time.sleep(0.1)
            self.fail(f"never {what}")

        until(lambda: ask("/health"), "up")
        run = ask("/runs", {"workflow": "mails", "as": "owner"})["id"]
        queued = until(lambda: ask(f"/runs/{run}").get("queued"), "queued")
        child = os.path.join(runs, queued[0]["child"] + ".jsonl")
        until(lambda: ask(f"/runs/{queued[0]['child']}").get("pending"), "asked")
        r = leashlang.read(d, "mails", child)
        q = r.questions[0]
        self.assertTrue(q.context["edits"])
        with self.assertRaisesRegex(leashlang.LeashError, "takes no `cc`"):
            r.answer(q.id, "approve", role="owner", edits={"cc": "x"}, resume=False)
        r = r.answer(q.id, "approve", role="owner", who="ana", edits={"body": "Tomorrow"})
        self.assertTrue(r.done, r)
        self.assertEqual(r.result["edited"], ["body"])
        self.assertEqual(Mail.sent, [{"to": "ann@example.com", "body": "Tomorrow"}])
        done = ask(f"/runs/{run}")["queued"][0]
        self.assertEqual((done["state"], done["edited"]["changed"]), ("made", ["body"]))


if __name__ == "__main__":
    unittest.main()
