#!/usr/bin/env python3
"""Checks every Leash listing of the book against the compiler.

A fenced block in docs/src/**/*.md is checked by its info string:

    ```leash            a whole program: `leash check` must accept it, and its
                        tests must pass
    ```leash,unplayed   the same, but its tests need what stands elsewhere
    ```leash,fails      a whole program the compiler must refuse; the block
                        that follows it, ```text, holds the refusal as printed
    ```leash,fragment   part of a program, shown for its shape: not checked
    ```leash,with=a.json  a whole program that reads a file beside it, which
                        the nearest block above it that is no program and
                        no output holds

    python3 docs/check-listings.py [--crash | --orders] [LEASH] [FILE.md ...]

With --crash each test is played with its process killed at each line of its
record too (`leash test --crash`), with --orders with what is side by side in
other orders (`leash test --orders`).
"""
import re, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
args = sys.argv[1:]
more = [a for a in args if a in ("--crash", "--orders")]
args = [a for a in args if a not in more]
leash = args.pop(0) if args and not args[0].endswith(".md") else str(ROOT / "target/release/leash")
files = [Path(a).resolve() for a in args] or sorted((ROOT / "docs/src").rglob("*.md"))
FENCE = re.compile(r"^```(\S*)\s*$")

def blocks(text):
    lines, i, out = text.split("\n"), 0, []
    while i < len(lines):
        m = FENCE.match(lines[i])
        if m and m.group(1):
            j = i + 1
            while j < len(lines) and not lines[j].startswith("```"):
                j += 1
            out.append((m.group(1), i + 1, "\n".join(lines[i + 1:j])))
            i = j
        i += 1
    return out

bad = checked = played = 0
for f in files:
    bs = blocks(f.read_text())
    for k, (info, line, body) in enumerate(bs):
        kind = info.split(",")
        if kind[0] != "leash" or "fragment" in kind:
            continue
        checked += 1
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "main.leash").write_text(body + "\n")
            for beside in (x[5:] for x in kind if x.startswith("with=")):
                # The nearest block above that is no program and no output.
                held = next(b for b in reversed(bs[:k]) if b[0].split(",")[0] not in ("leash", "text", "bash"))
                (Path(d) / beside).write_text(held[2] + "\n")
            plays = not {"fails", "unplayed"} & set(kind) and re.search(r"^test ", body, re.M)
            r = subprocess.run([leash, "check", d], capture_output=True, text=True)
            if plays and r.returncode == 0:
                played += 1
                r = subprocess.run([leash, "test", *more, d], capture_output=True, text=True, stdin=subprocess.DEVNULL)
        said = (r.stdout + r.stderr).replace(d + "/", "").replace(d, ".")
        where = f"{f.relative_to(ROOT)}:{line}"
        if "fails" in kind:
            if r.returncode == 0:
                bad += 1; print(f"{where}: marked `fails`, but the compiler accepts it")
                continue
            nxt = bs[k + 1] if k + 1 < len(bs) else None
            if not nxt or nxt[0] != "text":
                bad += 1; print(f"{where}: a `fails` listing needs the refusal in a ```text block after it")
                continue
            # Every line the book shows is one the compiler said; `…` leaves some out.
            shown = [l.strip() for l in nxt[2].split("\n") if l.strip() not in ("", "…", "...")]
            if not shown or any(l not in said for l in shown):
                bad += 1; print(f"{where}: the compiler says\n{said.strip()}\n  but the book shows\n{nxt[2].strip()}")
        elif r.returncode != 0:
            bad += 1; print(f"{where}: refused by the compiler (mark it ```leash,fragment if it is a part), or a test fails:\n{said.strip()}")
print(f"{checked} listing(s) checked, the tests of {played} played, {bad} wrong")
sys.exit(1 if bad else 0)
