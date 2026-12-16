"""Plays real Leash programs through the package. Needs the `leash` program
(LEASH_BIN, or on the PATH)."""

import json
import os
import tempfile
import textwrap
import unittest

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


if __name__ == "__main__":
    unittest.main()
