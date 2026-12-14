"""The book: docs/src/SUMMARY.md read in order, each page rendered with pandoc.

A page of docs/src (`ch04-01-declaring.md`, `std/text.md`) becomes one HTML
file of the site (`book/ch04-01-declaring.html`, `std/text.html`) with the
site's layout: the book's parts and chapters on the left, the page's headings
on the right, the previous and next pages at the bottom.
"""
import re, html, subprocess, posixpath
from pathlib import Path
from lib import hl, COPY_ICON

GITHUB = "https://github.com/nooticr/leash/blob/main/"

# ---------------------------------------------------------------- SUMMARY.md

def parse_summary(text):
    """Returns (items, pages). An item is a part title, a separator or a page;
    a page is a dict with src, title, level, number, kind, children, parent."""
    items, pages, stack = [], [], []
    part = None
    for ln in text.split("\n"):
        if not ln.strip() or ln.startswith("# "):
            continue
        m = re.match(r"^##\s+(.*)$", ln)
        if m:
            part = m.group(1).strip()
            items.append(dict(type="part", title=part)); stack = []; continue
        if ln.strip() == "---":
            items.append(dict(type="sep")); part = None; stack = []; continue
        m = re.match(r"^(\s*)(?:[-*]\s+)?\[(.+)\]\(([^)]*)\)\s*$", ln)
        if not m:
            continue
        indent, title, src = len(m.group(1).expandtabs(2)), m.group(2), m.group(3)
        bullet = ln.lstrip()[:1] in "-*"
        level = indent // 2 if bullet else -1  # -1: a prefix or suffix chapter
        pg = dict(type="page", src=src, title=title, level=max(level, 0), prefix=not bullet,
                  part=part, children=[], parent=None)
        pg["number"] = number_of(src, title)
        if level <= 0:
            items.append(pg); stack = [pg]
        else:
            while len(stack) > level: stack.pop()
            if stack:
                pg["parent"] = stack[-1]; stack[-1]["children"].append(pg)
            stack.append(pg)
        if src:
            pages.append(pg)
    return items, pages

def number_of(src, title):
    m = re.match(r"(?:.*/)?ch(\d\d)-(\d\d)", src)
    if m:
        c, s = int(m.group(1)), int(m.group(2))
        if c == 0: return ""
        return "%d." % c if s == 0 else "%d.%d." % (c, s)
    m = re.match(r"^([A-Z])\.\s", title)
    return m.group(1) + "." if m else ""

def plain_title(pg):
    """The title without the appendix letter: `A. Reference` -> `Reference`."""
    t = pg["title"]
    if re.match(r"^[A-Z]\.\s", t): t = t[3:]
    return t

def out_path(src):
    """docs/src path -> site path: std pages under std/, the rest under book/."""
    p = src[:-3] + ".html" if src.endswith(".md") else src
    return p if p.startswith("std/") else "book/" + p

def md_path(src):
    return "md/" + src

def strip_tags(s):
    return html.unescape(re.sub(r"<[^>]+>", "", s))

def inline_md(t):
    """A SUMMARY title such as ``Tasks and `ensure` `` as inline HTML."""
    parts = t.split("`")
    return "".join(("<code>%s</code>" if i % 2 else "%s") % html.escape(p, quote=False) for i, p in enumerate(parts))

# ---------------------------------------------------------------- one page

LANGS = {"leash": "leash", "sh": "bash", "bash": "bash", "shell": "bash", "console": "bash",
         "json": "json", "toml": "text", "yaml": "text", "text": "text", "": "text"}
LABELS = {"leash": "leash", "bash": "shell", "json": "json", "text": "text"}

def pandoc(md):
    return subprocess.run(["pandoc", "-f", "gfm", "-t", "html5", "--wrap=none", "--no-highlight"],
                          input=md, capture_output=True, text=True, check=True).stdout

def code_block(info, text, caption, after_fails):
    info = info.strip()
    lang, _, attrs = info.partition(",")
    attrs = [a.strip() for a in attrs.split(",") if a.strip()]
    lg = LANGS.get(lang.lower(), "text")
    label = lang.lower() if lang else "text"
    label = {"sh": "shell", "bash": "shell", "console": "shell"}.get(label, label)
    cls, tag = ["code"], ""
    if lg == "leash" and "fails" in attrs:
        cls.append("fails")
        tag = '<span class="tag tag-fails" title="The compiler refuses this program; the block below shows what it says">does not compile</span>'
    elif lg == "leash" and "fragment" in attrs:
        cls.append("fragment")
        tag = '<span class="tag tag-frag" title="A part of a program, shown for its shape">part of a program</span>'
    elif after_fails and lg == "text":
        cls.append("refusal"); label = "compiler output"
    text = text.rstrip("\n")
    block = ('<div class="%s"><div class="code-bar"><span class="lbl">%s</span>%s'
             '<button type="button" class="copy" data-copy="prev" aria-label="Copy code">%s<span class="t">Copy</span></button></div>'
             '<pre tabindex="0"><code>%s</code></pre></div>') % (" ".join(cls), html.escape(label), tag, COPY_ICON, hl(text, lg))
    if caption:
        return '<figure class="listing"><figcaption>%s</figcaption>%s</figure>' % (caption, block)
    return block

PRE = re.compile(r'(?:<p><em>(Listing\s[^\n]*?)</em></p>\s*)?<pre(?: class="([^"]*)")?><code>(.*?)</code></pre>', re.S)
ADMON = re.compile(r'<blockquote>\s*<p><strong>(Note|Warning|Tip|Important|Caution):?</strong>:?', re.I)

def render(md, src, page_of):
    """Markdown of the page at `src` -> (title, body HTML, headings).
    page_of maps a docs/src path to its site path."""
    m = re.match(r"\s*#\s+(.+?)\s*\n", md)
    title_md = m.group(1) if m else None
    body_md = md[m.end():] if m else md
    body = pandoc(body_md)
    title = pandoc(title_md).strip().removeprefix("<p>").removesuffix("</p>") if title_md else None

    # code blocks, with their listing caption; a ```text block right after a
    # ```leash,fails one is the compiler's refusal
    state = {"fails_end": None}
    def code_sub(m):
        cap, info, raw = m.group(1), m.group(2) or "", m.group(3)
        after = state["fails_end"] is not None and not m.string[state["fails_end"]:m.start()].strip()
        out = code_block(info, html.unescape(raw), cap, after)
        state["fails_end"] = m.end() if "fails" in info.split(",")[1:] else None
        return out
    body = PRE.sub(code_sub, body)

    # admonitions
    def ad_sub(m):
        k = m.group(1).lower()
        return '<blockquote class="admonition %s"><p><strong class="adm-t">%s</strong>' % (k, m.group(1).capitalize())
    body = ADMON.sub(ad_sub, body)

    # tables
    body = re.sub(r"<colgroup>.*?</colgroup>\s*", "", body, flags=re.S)
    body = body.replace("<table>", '<div class="tablewrap"><table>').replace("</table>", "</table></div>")

    # links between pages
    here = out_path(src)
    def link_sub(m):
        attr, href = m.group(1), m.group(2)
        if re.match(r"^[a-z]+:|^#|^/", href):
            return m.group(0)
        path, _, frag = href.partition("#")
        tgt = posixpath.normpath(posixpath.join(posixpath.dirname(src), path))
        if tgt in page_of:
            new = posixpath.relpath(page_of[tgt], posixpath.dirname(here))
        else:  # not a page of the book: the file in the repository
            new = GITHUB + posixpath.normpath("docs/src/" + tgt)
        return '%s="%s%s"' % (attr, html.escape(new), ("#" + frag) if frag else "")
    body = re.sub(r'(href|src)="([^"]+)"', link_sub, body)

    # headings: an anchor on each, and the list for "On this page"
    heads = []
    def h_sub(m):
        lvl, hid, inner = m.group(1), m.group(2), m.group(3)
        if lvl in ("2", "3"):
            heads.append((int(lvl), hid, strip_tags(inner).strip(), inner))
        return '<h%s id="%s"><a class="anchor" href="#%s">%s</a></h%s>' % (lvl, hid, hid, inner, lvl)
    body = re.sub(r'<h([2-6]) id="([^"]+)">(.*?)</h\1>', h_sub, body, flags=re.S)
    return title, body, heads

def first_line(md):
    """The first sentence of a page's first paragraph, as plain text. A
    paragraph that is all italics (a listing's caption, a placeholder) is used
    only when there is nothing else."""
    md = re.sub(r"^\s*#.*\n", "", md)
    fallback = ""
    for para in re.split(r"\n\s*\n", md):
        p = para.strip()
        if not p or p.startswith(("#", "```", "|", "<", "- ", "* ", ">")): continue
        p = re.sub(r"\s+", " ", p)
        italic = bool(re.fullmatch(r"[*_][^*_].*[*_]", p))
        p = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", p)
        p = re.sub(r"(\*\*|\*|__|`)", "", p).strip("_ ")
        s = re.match(r"(.+?[.!?])(\s|$)", p)
        line = (s.group(1) if s else p)[:240]
        if italic:
            fallback = fallback or line; continue
        return line
    return fallback

def search_entries(url, title, body, crumb):
    """Split a page at its h2 and h3 headings into entries for the index."""
    out = []
    parts = re.split(r'(<h[23] id="[^"]+">.*?</h[23]>)', body, flags=re.S)
    head, anchor = title, ""
    for part in parts:
        m = re.match(r'<h[23] id="([^"]+)">(.*)</h[23]>', part, re.S)
        if m:
            anchor, head = m.group(1), strip_tags(m.group(2)).strip(); continue
        txt = re.sub(r'<div class="code-bar">.*?</div>', " ", part, flags=re.S)
        txt = re.sub(r"\s+", " ", strip_tags(txt)).strip()
        if not txt and not anchor and out: continue
        out.append(dict(u=url, a=anchor, p=title, c=crumb, h=head, x=txt[:6000]))
    return out
