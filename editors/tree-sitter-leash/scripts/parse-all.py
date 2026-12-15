#!/usr/bin/env python3
"""Parse every Leash program of the repository with the tree-sitter grammar.

Every `.leash` file (examples/, compare/, stress/, tests/, editors/) and every
```leash listing of the book (docs/src/**/*.md, but not `leash,fails` or
`leash,fragment`: those do not compile, by design) must parse without an
ERROR or MISSING node. Exits 1 when one does not, and lists it.

    editors/tree-sitter-leash/scripts/parse-all.py [-v]

Needs the `tree-sitter` CLI on PATH (`npm i -g tree-sitter-cli`) and a C
compiler. Run from anywhere: paths are found from this file.
"""

import json
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
GRAMMAR = os.path.dirname(HERE)
ROOT = os.path.dirname(os.path.dirname(GRAMMAR))
SKIP_DIRS = {"target", "node_modules", ".git", ".claude"}


def leash_files():
    for top, dirs, files in os.walk(ROOT):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        for f in sorted(files):
            if f.endswith(".leash"):
                yield os.path.join(top, f)


def listings(out_dir):
    """The ```leash blocks of the book, each written to a file of its own."""
    docs = os.path.join(ROOT, "docs", "src")
    found = []
    for top, dirs, files in os.walk(docs):
        dirs.sort()
        for f in sorted(files):
            if not f.endswith(".md"):
                continue
            path = os.path.join(top, f)
            lines = open(path, encoding="utf-8").read().split("\n")
            i = 0
            while i < len(lines):
                m = re.match(r"^(\s*)```leash\s*$", lines[i])
                if m:
                    start = i + 1
                    j = start
                    while j < len(lines) and not lines[j].strip().startswith("```"):
                        j += 1
                    body = "\n".join(lines[start:j]) + "\n"
                    rel = os.path.relpath(path, ROOT)
                    name = re.sub(r"[^A-Za-z0-9]+", "_", rel) + f"_L{start + 1}.leash"
                    out = os.path.join(out_dir, name)
                    with open(out, "w", encoding="utf-8") as w:
                        w.write(body)
                    found.append((out, f"{rel}:{start + 1}"))
                    i = j
                i += 1
    return found


def parse(paths):
    """Which of `paths` parse with an ERROR or MISSING node."""
    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False) as f:
        f.write("\n".join(paths) + "\n")
        list_file = f.name
    try:
        r = subprocess.run(
            ["tree-sitter", "parse", "--quiet", "--json-summary", "--paths", list_file],
            capture_output=True,
            text=True,
            cwd=GRAMMAR,
        )
    finally:
        os.unlink(list_file)
    start = r.stdout.find("{")
    if start < 0:
        sys.exit("tree-sitter parse failed:\n" + r.stderr + r.stdout)
    summary = json.loads(r.stdout[start:])
    return {s["file"] for s in summary["parse_summaries"] if not s["successful"]}


def errors_in(path):
    """The ERROR and MISSING nodes of one file, as tree-sitter prints them."""
    r = subprocess.run(["tree-sitter", "parse", path], capture_output=True, text=True, cwd=GRAMMAR)
    return [l.strip() for l in r.stdout.split("\n") if l.strip().startswith(("(ERROR", "(MISSING"))]


def main():
    verbose = "-v" in sys.argv
    with tempfile.TemporaryDirectory() as tmp:
        files = [(p, os.path.relpath(p, ROOT)) for p in leash_files()]
        docs = listings(tmp)
        bad_paths = parse([p for p, _ in files + docs])
        failed = []
        for group, items in (("files", files), ("listings", docs)):
            bad = 0
            for path, label in items:
                errs = errors_in(path) if path in bad_paths else None
                if errs is not None:
                    bad += 1
                    failed.append((label, errs))
                elif verbose:
                    print(f"ok    {label}")
            ok = len(items) - bad
            pct = 100.0 * ok / len(items) if items else 100.0
            print(f"{group:9} {ok}/{len(items)} parse without errors ({pct:.1f}%)")
        for label, errs in failed:
            print(f"FAIL  {label}")
            for e in errs[:3]:
                print(f"        {e}")
        return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
