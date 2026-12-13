"""The cookbook's evaluator and optimizer, held: code is written, run
against a program that tests it, and written again with what the program
said, four rounds at most."""
import os
import subprocess
import sys

from held import Failed, ask, notify

HERE = os.path.dirname(os.path.abspath(__file__))
CHECK = os.path.join(HERE, "..", "spina", "evaluator", "check_stack.py")
JOB = "Implement a Stack with push(x), pop() and getMin(). All operations should be O(1)."


def evaluate(code: str, folder: str) -> str:
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "stack.py")
    with open(path, "w") as f:
        f.write(code)
    try:
        done = subprocess.run([sys.executable, "-I", CHECK, path], capture_output=True, text=True, timeout=30)
    except subprocess.TimeoutExpired:
        return "FAILED: the tests did not end in thirty seconds"
    return done.stdout.strip() or "FAILED: the tests said nothing"


def main(job: str = JOB, folder: str = "out", rounds: int = 4) -> str:
    before = ""
    for n in range(1, rounds + 1):
        draft = ask(
            f"Write this in Python, as a class named Stack: {job} Hand in the code alone: no markdown fence, no explanation."
            f"\nWhat you hand in is then run against tests, and written again until they pass. This is round {n} of {rounds}.{before}",
            checks=[
                (lambda d: "class Stack" in d, "a class named Stack"),
                (lambda d: all(f"def {m}" in d for m in ("push", "pop", "getMin")), "the three methods, by their names: push, pop, getMin"),
                (lambda d: "```" not in d, "the code alone, with no markdown fence"),
                (lambda d: len(d.split("\n")) >= 8, "a whole class, not a line"),
                (lambda d: len(d.split("\n")) <= 80, "one class, once"),
            ],
            retries=1,
            told="No stack was written",
        )
        report = evaluate(draft, folder)
        if report.startswith("OK"):
            return draft
        before += f"\n\nRound {n} handed in:\n{draft}\nThe tests said: {report}"
    notify("owner", "No stack was written")
    raise Failed(f"after {rounds} rounds the tests still said: {report}")
