"""Run Leash workflows from Python.

Leash checks, plays and journals the workflow; this package starts the
`leash` program installed on the machine and reads the journal it writes.
Nothing of the run is decided here.

    import leashlang

    run = leashlang.run("support", "handle", inputs={"ticket": t}, role="owner")
    if run.waiting:
        q = run.questions[0]
        run = run.answer(q.id, "approve", role="owner")
    print(run.outcome, run.result)
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Optional

__all__ = ["run", "check", "test", "Run", "Question", "LeashError", "binary"]
__version__ = "0.1.0"


class LeashError(Exception):
    """`leash` refused the program, or could not run it."""

    def __init__(self, message: str, code: int = 1):
        super().__init__(message)
        self.code = code


def binary() -> str:
    """The `leash` program: `LEASH_BIN`, else the one on the PATH."""
    found = os.environ.get("LEASH_BIN") or shutil.which("leash")
    if not found:
        raise LeashError(
            "no `leash` program on this machine: install it "
            "(curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh) "
            "or set LEASH_BIN"
        )
    return found


@dataclass
class Question:
    """A question the run is waiting on a person for (an `ask`)."""

    id: str
    roles: list[str]
    message: str
    choices: list[str]
    context: dict[str, Any] = field(default_factory=dict)


@dataclass
class Run:
    """A run, as its journal says it stands."""

    program: str
    workflow: str
    journal: str
    outcome: str  # "done", "failed", "waiting" or "cancelled"
    result: Any = None
    reason: Optional[str] = None
    questions: list[Question] = field(default_factory=list)
    printed: str = ""
    events: list[dict[str, Any]] = field(default_factory=list)

    @property
    def done(self) -> bool:
        return self.outcome == "done"

    @property
    def waiting(self) -> bool:
        return self.outcome == "waiting"

    def answer(
        self,
        ask_id: str,
        choice: str,
        role: str,
        value: Any = None,
        who: Optional[str] = None,
        resume: bool = True,
        timeout: Optional[float] = None,
        edits: Optional[dict[str, Any]] = None,
    ) -> "Run":
        """Answers a question (`approve`, `reject`, `retry`, `provide`,
        `abort`), then plays the run on from where it waited. `edits`, with
        `approve`: the inputs of a queued call to change before it is made."""
        args = [binary(), "answer", self.journal, ask_id, choice, "--as", role, "--program", self.program]
        if value is not None:
            args += ["--value", json.dumps(value)]
        if edits is not None:
            args += ["--edits", json.dumps(edits)]
        if who:
            args += ["--who", who]
        done = subprocess.run(args, capture_output=True, text=True, timeout=timeout)
        if done.returncode != 0:
            raise LeashError((done.stderr or done.stdout).strip(), done.returncode)
        if not resume:
            return read(self.program, self.workflow, self.journal)
        return run(self.program, self.workflow, role=role, journal=self.journal, timeout=timeout)


def read(program: str, workflow: str, journal: str, printed: str = "") -> Run:
    """A run as its journal stands."""
    events: list[dict[str, Any]] = []
    with open(journal, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                events.append(json.loads(line))
    outcome, result, reason = "waiting", None, None
    asked: dict[str, Question] = {}
    for e in events:
        kind, data = e.get("kind"), e.get("data") or {}
        if kind == "ask.waiting":
            q = Question(
                id=str(data.get("id", e.get("addr"))),
                roles=list(data.get("roles") or []),
                message=str(data.get("message", "")),
                choices=list(data.get("choices") or []),
                context=dict(data.get("context") or {}),
            )
            asked[q.id] = q
        elif kind in ("ask.answered", "ask.done", "ask.rejected", "ask.timeout", "ask.escalated"):
            asked.pop(str(data.get("id", e.get("addr"))), None)
        elif kind == "run.done":
            outcome, result = "done", data.get("output")
        elif kind == "run.failed":
            outcome, reason = "failed", data.get("reason")
        elif kind == "run.cancelled":
            outcome, reason = "cancelled", data.get("reason")
    if outcome == "done" and isinstance(result, str):
        # A result that is a record or a list is written as JSON.
        try:
            result = json.loads(result)
        except ValueError:
            pass
    return Run(
        program=program,
        workflow=workflow,
        journal=journal,
        outcome=outcome,
        result=result,
        reason=reason,
        questions=list(asked.values()) if outcome == "waiting" else [],
        printed=printed,
        events=events,
    )


def run(
    program: str,
    workflow: str = "main",
    inputs: Optional[dict[str, Any]] = None,
    role: Optional[str] = None,
    context: Optional[dict[str, Any]] = None,
    journal: Optional[str] = None,
    tenant: Optional[str] = None,
    env: Optional[dict[str, str]] = None,
    timeout: Optional[float] = None,
) -> Run:
    """Plays a workflow of the program in `program` (a folder), until it is
    done, fails or waits on a person. Give the same `journal` again to go on
    with a run that waited."""
    program = str(Path(program))
    if journal is None:
        journal = tempfile.mkstemp(prefix="leash-run-", suffix=".jsonl")[1]
        os.unlink(journal)
    args = [binary(), "run", program, workflow, "--journal", journal, "--quiet", "yes", "--view", "lines"]
    if inputs:
        args += ["--input", json.dumps(inputs)]
    if context:
        args += ["--context", json.dumps(context)]
    if role:
        args += ["--as", role]
    if tenant:
        args += ["--tenant", tenant]
    full_env = None
    if env:
        full_env = dict(os.environ)
        full_env.update(env)
    done = subprocess.run(args, capture_output=True, text=True, env=full_env, timeout=timeout)
    if not os.path.exists(journal) or os.path.getsize(journal) == 0:
        # Refused before anything ran: the program, or the inputs.
        raise LeashError((done.stderr + done.stdout).strip() or f"leash exited {done.returncode}", done.returncode)
    return read(program, workflow, journal, printed=done.stdout)


def check(program: str) -> list[str]:
    """`leash check`: the compiler's errors, or [] when the program is sound."""
    done = subprocess.run([binary(), "check", str(program)], capture_output=True, text=True)
    if done.returncode == 0:
        return []
    return [l for l in (done.stdout + done.stderr).splitlines() if l.strip()]


def test(program: str) -> bool:
    """`leash test`: whether every test of the program passes."""
    done = subprocess.run([binary(), "test", str(program)], capture_output=True, text=True)
    return done.returncode == 0
