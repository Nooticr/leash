"""Fetches the published workflows and writes their code cells out, as they are.

    python3 compare/harness/fetch.py compare/.work/orig

The notebooks are Anthropic's "Building effective agents" patterns
(anthropics/anthropic-cookbook, patterns/agents). Nothing of them is kept
in this repository: they are read from where they are published.
"""
import json
import sys
import urllib.request

BASE = "https://raw.githubusercontent.com/anthropics/anthropic-cookbook/main/patterns/agents/"
NOTEBOOKS = ["basic_workflows", "evaluator_optimizer", "orchestrator_workers"]


def main(out: str) -> None:
    import os

    os.makedirs(out, exist_ok=True)
    for name in NOTEBOOKS:
        with urllib.request.urlopen(BASE + name + ".ipynb", timeout=60) as r:
            nb = json.load(r)
        cells = ["".join(c["source"]) for c in nb["cells"] if c["cell_type"] == "code"]
        with open(os.path.join(out, name + ".cells.json"), "w") as f:
            json.dump(cells, f)
        print(f"{name}: {len(cells)} code cells, {sum(c.count(chr(10)) + 1 for c in cells)} lines")


if __name__ == "__main__":
    main(sys.argv[1])
