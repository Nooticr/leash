"""What the five workflows share: a model is asked, told what its answer
is held to, what it hands in is read as the type asked for and checked,
and it is asked again with the reason when a check fails. After the last
attempt the owner is told and the run fails with the reason.
"""
import json
import os
import re
import sys
from typing import Callable, Sequence

from pydantic import TypeAdapter, ValidationError

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "harness"))
import util  # noqa: E402  (the notebooks' `llm_call`)


# Why an answer was refused, each time one was: for whoever reads a run.
refusals: list[str] = []


class Failed(Exception):
    """A step gave nothing that passed its checks."""


def notify(role: str, text: str) -> None:
    print(f"[to {role}] {text}", file=sys.stderr)


def unfenced(text: str) -> str:
    fenced = re.search(r"```(?:\w+)?\n(.*?)```", text, re.DOTALL)
    return (fenced.group(1) if fenced else text).strip()


def ask(
    goal: str,
    kind: type = str,
    checks: Sequence[tuple[Callable, str]] = (),
    system: str = "",
    retries: int = 2,
    told: str = "A step gave nothing",
):
    """Asks for a `kind`, holds it to `checks` (each a test and the words
    that say what it wants), and asks again with what was wrong."""
    adapter = TypeAdapter(kind)
    prompt = goal
    if kind is not str:
        schema = json.dumps(adapter.json_schema())
        prompt += f"\n\nAnswer with JSON alone, no other text, matching this schema:\n{schema}"
    if checks:
        # Said before the first answer, not only after a refusal: told
        # "at most four hundred words" afterwards alone, a model that had
        # written 427 wrote 448.
        prompt += "\n\nYour answer is accepted only if every one of these holds:" + "".join(f"\n- {w}" for _, w in checks)
    reason = ""
    for _ in range(retries + 1):
        if reason:
            refusals.append(reason)
        again = f"\n\nYour last answer was refused: {reason}. Answer again." if reason else ""
        text = util.llm_call(prompt + again, system)
        try:
            value = text.strip() if kind is str else adapter.validate_json(unfenced(text))
        except ValidationError as e:
            reason = f"it is not the JSON asked for ({e.errors()[0]['msg']})"
            continue
        if value in ("", [], None):
            reason = "nothing was handed in"
            continue
        wrong = []
        for test, words in checks:
            try:
                passed = test(value)
            except Exception:
                passed = False
            if not passed:
                wrong.append(words)
        if not wrong:
            return value
        reason = "; ".join(wrong)
    refusals.append(reason)
    notify("owner", told)
    raise Failed(f"{told}: {reason}")
