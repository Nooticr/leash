#!/usr/bin/env python3
"""check-links.py BOOK_DIR REPO_ROOT

Checks the links of the built book: every relative link reaches a page and an
anchor that exist; every link into the repository on GitHub names a path that
exists here; every link to a heading of SPEC.md names one that exists.
"""
import re, sys, os
from pathlib import Path
root = Path(sys.argv[1]); repo = Path(sys.argv[2])
bad = 0
ids = {}
def getids(p):
    if p not in ids:
        ids[p] = set(re.findall(r'\bid="([^"]+)"', p.read_text()))
    return ids[p]
spec_heads = set()
fenced=False
for l in (repo/"SPEC.md").read_text().split("\n"):
    if l.startswith("```"): fenced = not fenced
    m = re.match(r"^#{1,6} (.*)", l)
    if m and not fenced:
        s = re.sub(r"[^\w\- ]", "", m.group(1).strip().lower()).replace(" ", "-"); spec_heads.add(s)
for p in root.rglob("*.html"):
    if p.name in ("print.html", "404.html"): continue
    for href in re.findall(r'href="([^"]+)"', p.read_text()):
        if href.startswith(("mailto:", "javascript:")): continue
        if href.startswith("http"):
            m = re.match(r"https://github.com/nooticr/leash/(blob|tree)/main/([^#]*)(?:#(.*))?$", href)
            if m:
                path = repo / m.group(2)
                if not path.exists(): print(p.relative_to(root), "missing in repo:", href); bad += 1
                elif m.group(2) == "SPEC.md" and m.group(3) and m.group(3) not in spec_heads:
                    print(p.relative_to(root), "bad SPEC anchor:", href); bad += 1
            continue
        if href.startswith("#"):
            t, frag = p, href[1:]
        else:
            t, _, frag = href.partition("#")
            t = (p.parent / t).resolve() if t else p
        if t.is_dir(): t = t / "index.html"
        if not Path(t).exists():
            print(p.relative_to(root), "missing file:", href); bad += 1; continue
        if frag and frag not in getids(Path(t)):
            print(p.relative_to(root), "missing anchor:", href); bad += 1
print("bad links:", bad)

sys.exit(1 if bad else 0)
