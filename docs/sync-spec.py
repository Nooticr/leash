#!/usr/bin/env python3
"""Fills the SPEC extracts of the book from ../SPEC.md.

A chapter of the book marks where a part of the specification belongs:

    <!-- spec:begin "4. Workflow and task" -->
    ...whatever is here is replaced...
    <!-- spec:end -->

The quoted text is the start of a heading of SPEC.md (any level). The whole
section is taken, its subsections too; with `intro` after it, only the text
before its first subsection. `level=N` sets the level the heading has in the
book (default 2; subsections keep their depth below it). The text is the
SPEC's own: only the references to a section (`§5`) become links, and the
paths of examples become links to the repository.

    python3 docs/sync-spec.py           rewrite the chapters
    python3 docs/sync-spec.py --check   fail if a chapter is not as SPEC.md says
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC = ROOT / "SPEC.md"
SRC = ROOT / "docs" / "src"
GITHUB = "https://github.com/nooticr/leash"
SPEC_URL = f"{GITHUB}/blob/main/SPEC.md"

FENCE = re.compile(r"^\s*```")


def slug(heading: str) -> str:
    s = heading.strip().lower()
    s = re.sub(r"[^\w\- ]", "", s)
    return s.replace(" ", "-")


def parse(lines):
    """(index, level, text) of each heading outside code fences."""
    out, fenced = [], False
    for i, line in enumerate(lines):
        if FENCE.match(line):
            fenced = not fenced
        elif not fenced:
            m = re.match(r"^(#{1,6}) (.*)$", line)
            if m:
                out.append((i, len(m.group(1)), m.group(2)))
    return out


def link_sections(text, anchors):
    """`§5` -> a link to that section of SPEC.md; code is left alone."""
    out, fenced = [], False
    for line in text.split("\n"):
        if FENCE.match(line):
            fenced = not fenced
        if not fenced and "§" in line:
            parts = re.split(r"(`[^`]*`)", line)
            for k in range(0, len(parts), 2):
                parts[k] = re.sub(
                    r"§(\d+)",
                    lambda m: f"[§{m.group(1)}]({SPEC_URL}#{anchors[m.group(1)]})"
                    if m.group(1) in anchors
                    else m.group(0),
                    parts[k],
                )
            line = "".join(parts)
        out.append(line)
    return "\n".join(out)


def link_paths(text):
    """(examples/x/main.leash) -> a link into the repository."""

    def fix(m):
        target = m.group(1)
        if re.match(r"^(https?:|#|mailto:)", target):
            return m.group(0)
        kind = "tree" if target.endswith("/") else "blob"
        return f"]({GITHUB}/{kind}/main/{target})"

    return re.sub(r"\]\(([^)]*)\)", fix, text)


def extract(lines, heads, title, intro, level):
    found = [h for h in heads if h[2].startswith(title)]
    if not found:
        sys.exit(f"sync-spec: no heading starting with {title!r} in SPEC.md")
    idx, lvl, _ = found[0]
    end = len(lines)
    for j, l2, _ in heads:
        if j > idx and (l2 <= lvl or (intro and l2 > lvl)):
            end = j
            break
    body = lines[idx:end]
    # Demote or raise the headings so that the first sits at `level`.
    shift = level - lvl
    out, fenced = [], False
    for line in body:
        if FENCE.match(line):
            fenced = not fenced
        m = None if fenced else re.match(r"^(#{1,6}) (.*)$", line)
        if m:
            line = "#" * max(1, min(6, len(m.group(1)) + shift)) + " " + m.group(2)
        out.append(line)
    while out and not out[-1].strip():
        out.pop()
    return "\n".join(out)


def main():
    check = "--check" in sys.argv
    lines = SPEC.read_text().split("\n")
    heads = parse(lines)
    anchors = {}
    for _, lvl, text in heads:
        m = re.match(r"^(\d+)\. ", text)
        if lvl == 2 and m:
            anchors[m.group(1)] = slug(text)
    pat = re.compile(
        r'(<!-- spec:begin "([^"]+)"((?: intro| level=\d)*) -->\n)(.*?)(<!-- spec:end -->)',
        re.S,
    )
    stale = []
    for path in sorted(SRC.rglob("*.md")):
        text = path.read_text()
        if "spec:begin" not in text:
            continue

        def fill(m):
            opts = m.group(3)
            lm = re.search(r"level=(\d)", opts)
            level = int(lm.group(1)) if lm else 2
            body = extract(lines, heads, m.group(2), " intro" in opts, level)
            body = link_paths(link_sections(body, anchors))
            return f"{m.group(1)}\n{body}\n\n{m.group(5)}"

        new = pat.sub(fill, text)
        if new != text:
            stale.append(path)
            if not check:
                path.write_text(new)
    if check and stale:
        for p in stale:
            print(f"out of date: {p.relative_to(ROOT)}", file=sys.stderr)
        sys.exit(1)
    print("docs are in step with SPEC.md" if check else f"synced {len(stale)} chapter(s)")


main()
