"""Builds the site from the book.

    python3 site/src/build.py

Reads docs/src/SUMMARY.md and writes, under site/:

    index.html          the landing page: the illustrated hero and the ways in
    book/*.html         every page of the book (std/ pages under std/)
    md/*.md             each page's Markdown, as written in docs/src
    search-index.js     the search index of every page
    llms.txt            the index for agents; llms-full.txt is the whole book, then SPEC.md
    spec.md             SPEC.md as it is

Needs pandoc. LEASH_SUMMARY and LEASH_SPEC override the paths of SUMMARY.md
and SPEC.md (the pages are read beside the SUMMARY).
"""
import html, json, os, re, shutil, sys
from pathlib import Path
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from lib import code, COPY_ICON
import hero, book

ROOT = HERE.parent.parent
SITE_DIR = HERE.parent
SUMMARY = Path(os.environ.get("LEASH_SUMMARY", ROOT / "docs" / "src" / "SUMMARY.md"))
SRC = ROOT / "docs" / "src"
SPEC = Path(os.environ.get("LEASH_SPEC", ROOT / "SPEC.md"))
SITE = "https://nooticr.github.io/leash"

LOGO = '<svg viewBox="0 0 512 512" aria-hidden="true"><rect width="512" height="512" rx="112" fill="var(--coral)"/><path d="M140 120 V 352 H 268" fill="none" stroke="#fff8ee" stroke-width="60" stroke-linecap="round" stroke-linejoin="round"/><circle cx="344" cy="352" r="54" fill="none" stroke="#fff8ee" stroke-width="36"/></svg>'
CHEV = '<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M7 5l5 5-5 5"/></svg>'
MENU = '<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M3 5h14M3 10h14M3 15h14"/></svg>'
SEARCH_ICO = '<svg class="ico" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="9" cy="9" r="6"/><path d="M14 14l4 4"/></svg>'
THEME_BTN = '<button id="theme" class="iconbtn themeico" type="button" aria-label="Switch theme"><svg class="moon-i" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path d="M16 12.5A7 7 0 0 1 7.5 4a7 7 0 1 0 8.5 8.5z"/></svg><svg class="sun" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><circle cx="10" cy="10" r="3.5"/><path d="M10 2v2M10 16v2M2 10h2M16 10h2M4.3 4.3l1.4 1.4M14.3 14.3l1.4 1.4M4.3 15.7l1.4-1.4M14.3 5.7l1.4-1.4"/></svg></button>'

# ---------------------------------------------------------------- the book, read

items, pages = book.parse_summary(SUMMARY.read_text())
page_of = {pg["src"]: book.out_path(pg["src"]) for pg in pages}
for pg in pages:
    pg["md"] = (SRC / pg["src"]).read_text() if (SRC / pg["src"]).exists() else "# %s\n" % pg["title"]
    pg["url"] = page_of[pg["src"]]
    t, body, heads = book.render(pg["md"], pg["src"], page_of)
    pg["h1"] = t or book.inline_md(book.plain_title(pg))
    pg["body"], pg["heads"] = body, heads
    pg["line"] = book.first_line(pg["md"])

def first(name):
    for pg in pages:
        if pg["src"] == name: return pg["url"]
    return pages[0]["url"]
START = first("ch01-00-getting-started.md")
INTRO = first("ch00-00-introduction.md")
TUTORIAL = first("ch02-00-support-desk.md")
STD = first("std/index.md")
REFERENCE = first("appendix-01-reference.md")
INSTALL_PAGE = first("ch01-01-installation.md")

def crumb(pg):
    m = re.match(r"(?:.*/)?ch(\d\d)-(\d\d)", pg["src"])
    if m and int(m.group(1)) > 0:
        c = "Chapter %d" % int(m.group(1))
        par = pg["parent"]
        return c + (" &middot; " + book.inline_md(par["title"]) if par and int(m.group(2)) else "")
    if re.match(r"^[A-Z]\.\s", pg["title"]): return "Appendix " + pg["title"][0]
    if pg["src"].startswith("std/"): return "Library" if pg["src"] == "std/index.md" else "Standard library"
    return pg["part"] or "The Leash book"

# ---------------------------------------------------------------- shared parts

def head(title, root, desc, extra=""):
    return f'''<!doctype html>
<html lang="en" data-root="{root}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{html.escape(desc, quote=True)}">
<meta name="color-scheme" content="dark light">
<script>try{{var t=localStorage.getItem('leash-theme');if(t==='dark'||t==='light')document.documentElement.setAttribute('data-theme',t)}}catch(e){{}}</script>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Fraunces:ital,opsz,wght,SOFT@0,9..144,400..700,0..100;1,9..144,400..600,0..100&family=Inter:ital,wght@0,400;0,500;0,600;1,400&family=JetBrains+Mono:wght@400;500;600&display=swap" rel="stylesheet">
<link rel="icon" href="{root}logo.svg" type="image/svg+xml">
<link rel="icon" href="{root}logo.png" type="image/png">
<link rel="stylesheet" href="{root}style.css">
{extra}</head>
'''

def topbar(root, home_href, menu):
    mb = ('<button id="menu" class="iconbtn menubtn" type="button" aria-label="Show the table of contents" aria-expanded="false" aria-controls="sidebar">%s</button>' % MENU) if menu else ""
    return f'''<header class="topbar">
  {mb}<a class="brand" href="{home_href}" aria-label="Leash, home">{LOGO}<span>Leash</span></a>
  <nav class="topnav" aria-label="Site"><a href="{root}{INTRO}">Book</a><a href="{root}{STD}">Library</a><a href="{root}{REFERENCE}">Reference</a><a href="{root}llms.txt">llms.txt</a></nav>
  <div class="search" role="search">
    {SEARCH_ICO}
    <input id="q" type="search" placeholder="Search the book" aria-label="Search the book" autocomplete="off" spellcheck="false" role="combobox" aria-expanded="false" aria-controls="results" aria-autocomplete="list">
    <div id="results" class="results" role="listbox" aria-label="Search results"></div>
  </div>
  {THEME_BTN}
</header>
'''

def footer(root, printable):
    pr = '<a href="%sdocs/%s">This page in the printable book</a>' % (root, printable) if printable else '<a href="%sdocs/">The printable book</a>' % root
    return f'''<footer class="site"><div class="wrap">
  <p><b>Leash</b> (Leashlang), by Nooticr. The rules are in <a href="https://github.com/nooticr/leash/blob/main/SPEC.md">SPEC.md</a>; this book explains them.</p>
  <nav class="foot-links" aria-label="More"><a href="{root}{INTRO}">The book</a><a href="{root}{STD}">Standard library</a><a href="{root}{REFERENCE}">Reference</a>{pr}<a href="{root}llms.txt">llms.txt</a><a href="{root}llms-full.txt">llms-full.txt</a><a href="https://github.com/nooticr/leash">GitHub</a></nav>
</div></footer>
<script src="{root}app.js"></script>
</body>
</html>
'''

def sidebar(cur, root):
    here = os.path.dirname(cur["url"]) if cur else ""
    def href(pg):
        return os.path.relpath(pg["url"], here) if cur else pg["url"]
    def ancestors(pg):
        a = set()
        while pg: a.add(id(pg)); pg = pg["parent"]
        return a
    open_ids = ancestors(cur) if cur else set()
    def entry(pg, depth):
        kids = pg["children"]
        on = cur is pg
        no = '<span class="no">%s</span>' % pg["number"] if pg["number"] else ""
        title = book.inline_md(book.plain_title(pg) if pg["number"].endswith(".") and re.match(r"^[A-Z]\.$", pg["number"]) else pg["title"])
        a = '<a href="%s"%s>%s<span class="tt">%s</span></a>' % (html.escape(href(pg)), ' aria-current="page"' if on else "", no, title)
        is_open = id(pg) in open_ids
        cls = ["sb-ch"] + (["has-kids"] if kids else []) + (["open"] if is_open and kids else []) + (["current"] if on else [])
        fold = ('<button type="button" class="sb-fold" aria-expanded="%s" aria-label="Sections of %s">%s</button>' % (
            "true" if is_open else "false", html.escape(book.strip_tags(title)), CHEV)) if kids else ""
        sub = ('<ol class="sb-sub">%s</ol>' % "".join(entry(k, depth + 1) for k in kids)) if kids else ""
        return '<li class="%s"><div class="sb-row">%s%s</div>%s</li>' % (" ".join(cls), a, fold, sub)
    o = []
    for it in items:
        if it["type"] == "part": o.append('<li class="sb-part">%s</li>' % html.escape(it["title"]))
        elif it["type"] == "sep": o.append('<li class="sb-sep" aria-hidden="true"></li>')
        else: o.append(entry(it, 0))
    return ('<nav class="sidebar" id="sidebar" aria-label="Table of contents"><div class="sb-inner">'
            '<a class="sb-home" href="%s">The Leash book</a><ol class="sb-toc">%s</ol></div></nav>' % (html.escape(os.path.relpath("index.html", here) if cur else "index.html"), "".join(o)))

def on_this_page(heads):
    if len(heads) < 1: return "", ""
    lis = []
    for lvl, hid, text, inner in heads:
        lis.append('<li class="l%d"><a href="#%s">%s</a></li>' % (lvl, hid, html.escape(text)))
    ol = "<ol>%s</ol>" % "".join(lis)
    side = '<aside class="otp" aria-labelledby="otp-h"><div class="otp-title" id="otp-h">On this page</div>%s</aside>' % ol
    inline = '<details class="otp-inline"><summary>On this page</summary>%s</details>' % ol
    return side, inline

def pager(i, here):
    prv = pages[i - 1] if i else None
    nxt = pages[i + 1] if i + 1 < len(pages) else None
    def a(pg, cls, small, rel):
        return '<a class="%s" href="%s" rel="%s"><small>%s</small><b>%s%s</b></a>' % (
            cls, html.escape(os.path.relpath(pg["url"], here)), rel, small,
            ('<span class="no">%s</span> ' % pg["number"]) if pg["number"] and not re.match(r"^[A-Z]\.$", pg["number"]) else "",
            book.inline_md(pg["title"]))
    o = '<nav class="pager" aria-label="Previous and next page">'
    o += a(prv, "prev", "Previous", "prev") if prv else '<span class="gap"></span>'
    o += a(nxt, "next", "Next", "next") if nxt else '<a class="next" href="%s"><small>The end</small><b>Back to the start</b></a>' % html.escape(os.path.relpath("index.html", here))
    return o + "</nav>"

# ---------------------------------------------------------------- a book page

def book_page(i, pg):
    here = os.path.dirname(pg["url"])
    root = os.path.relpath(".", here) + "/"
    side, inline = on_this_page(pg["heads"])
    title_txt = book.strip_tags(pg["h1"])
    desc = pg["line"] or title_txt
    printable = pg["src"][:-3] + ".html"
    mdrel = os.path.relpath(book.md_path(pg["src"]), here)
    tools = ('<div class="mdtools"><button type="button" class="mdcopy" data-copy-md="page" aria-label="Copy this page as Markdown">%s<span class="t">Copy as Markdown</span></button>'
             '<a class="mdlink" href="%s">%s</a></div>') % (COPY_ICON, html.escape(mdrel), html.escape(pg["src"]))
    out = head("%s - The Leash book" % html.escape(title_txt), root, desc)
    out += '<body class="bookpage">\n<a class="skip" href="#content">Skip to the text</a>\n'
    out += topbar(root, root + "index.html", True)
    out += '<div class="book">%s<div class="sb-backdrop" id="sb-backdrop" hidden></div>' % sidebar(pg, root)
    out += '<main class="page" id="main"><article class="content" id="content">'
    out += '<div class="crumb">%s</div><h1>%s</h1>%s%s' % (crumb(pg), pg["h1"], tools, inline)
    out += pg["body"]
    out += pager(i, here)
    out += '</article>%s</main></div>' % side
    out += '<script type="text/markdown" id="md-page">%s</script>\n' % pg["md"].replace("</", "<\\/")
    out += footer(root, printable)
    return out

# ---------------------------------------------------------------- the landing page

EXAMPLE = '''// The model: fetched once, then read from a cache on this machine.
let model = await hub::text::qwen_0_5b

// The agent that runs it.
agent here(company: Text) {
  provider: local
  model: model
  system: "You write for {company}: short, warm, and never more than asked."
  on fail {
    retry 2
    notify owner "The note for {company} did not get there"
    abort
  }
}

use tools { word_count }
use roles { owner }

// The task says what "done" means. The engine refuses anything else.
task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  tools: [word_count]
  ensure note.contains(name)               else "the note names the person"
  ensure note.contains(company)            else "it names the company"
  ensure note.words <= 30                  else "at most thirty words"
  ensure note.lower.contains("welcome")    else "it welcomes them"
}

// What `leash run` plays.
main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: here(company)

  run welcome(name, company) -> note
  ensure note.exists
  return note
}'''

ENTRIES = [
    ("Start here", "Install Leash, then write and run a first workflow and a first agent.", START, "Chapter 1"),
    ("The tutorial", "Build a support desk, from one message to a team that asks a person before it refunds.", TUTORIAL, "Chapter 2"),
    ("Standard library", "Every type and every method, one page per type, each with an example.", STD, "Library"),
    ("Reference", "Every construct of the language, what it means, and a checked example.", REFERENCE, "Appendix A"),
]

def landing():
    cards = "".join('<li><a class="entry" href="%s"><span class="e-k">%s</span><b>%s</b><span class="e-d">%s</span><span class="e-go" aria-hidden="true">%s</span></a></li>' % (
        href, k, t, d, CHEV) for t, d, href, k in ENTRIES)
    out = head("Leash: a programming language for agent workflows", "", "Leash is a programming language for agent workflows. The program is the plan. A task is done when its checks pass.",
               '<meta name="claude:search" content="Leash is a programming language for agent workflows, made by Nooticr. The engine holds the order of the work and decides when a task is done; the agent never does. The book explains the language chapter by chapter; the standard library and the reference list every type and construct.">\n')
    out += '<body id="top" class="landing">\n<a class="skip" href="#for">Skip to the content</a>\n'
    out += topbar("", "#top", False)
    out += f'''<main id="main">
<section class="hero" aria-labelledby="h1">
  <div class="hero-text">
    <div class="eyebrow">Leashlang, by Nooticr</div>
    <h1 class="title" id="h1">A programming language for <em>agent workflows.</em></h1>
    <p class="lede"><strong>The engine holds the order of the work and decides when a task is done. The agent never does.</strong> The program is the plan, and the agent does the work inside each step.</p>
    <div class="cta">
      <a class="btn solid" href="{START}">Get started</a>
      <a class="btn ghost" href="{INTRO}">Read the book</a>
    </div>
  </div>
  <div class="scene">{hero.hero_svg()}
    <aside class="trailhead" aria-labelledby="th-h">
      <div class="th-top"><span class="th-k" id="th-h">Start the trail</span><span class="badge">Linux x86_64</span></div>
      <div class="mini"><span class="th-p" aria-hidden="true">$</span><code id="hero-cmd"><span class="l1">curl --proto '=https' --tlsv1.2 -sSf</span> <span class="l2">https://nooticr.github.io/<wbr>leash/<wbr>install.sh | sh</span></code><button class="cp" type="button" data-copy="hero-cmd" aria-label="Copy the install command"><span class="t">Copy</span></button></div>
      <div class="th-foot"><span>macOS and Windows soon: <a href="{INSTALL_PAGE}">build from source</a></span><a class="th-gh" href="https://github.com/nooticr/leash">GitHub <span aria-hidden="true">&#8599;</span></a></div>
    </aside>
  </div>
  {hero.legend()}
  <p class="scene-note">fixed plan &middot; examples/welcome &middot; fingerprint 76222b476381</p>
</section>

<section class="band" id="for" aria-labelledby="for-h">
  <div class="wrap split">
    <div class="for-text">
      <h2 id="for-h">What Leash is for</h2>
      <p class="sub">Give an agent a list of steps and it will skip one, stop early, or say &ldquo;done&rdquo; when it is not. A longer prompt does not fix that: the model is still the one holding the list. In Leash the list is the program, and the engine plays it.</p>
      <ul class="points">
        <li><b>The order is fixed before anything runs.</b> A program compiles to a plan; a run follows it step by step, and refuses a plan that changed under it.</li>
        <li><b>A task is done when its checks pass.</b> Each <code>ensure</code> is checked by the engine, not by the model. A refusal says what was measured, and the model tries again.</li>
        <li><b>Nothing fails in silence.</b> A failure retries, then tells or asks a person the program names. Every step goes to a journal that <code>leash audit</code> can prove.</li>
      </ul>
    </div>
    <div>{code("examples/start/main.leash", "leash", EXAMPLE)}</div>
  </div>
</section>

<section class="band" id="ways" aria-labelledby="ways-h">
  <div class="wrap">
    <h2 id="ways-h">Read the book</h2>
    <p class="sub">The Leash book teaches the language in the order you need it, one construct at a time, each with a program you can run.</p>
    <ol class="entries">{cards}</ol>
    <aside class="agents" aria-labelledby="ag-h">
      <div><b id="ag-h">Teaching Leash to an agent?</b> Every page is also plain Markdown. Give an agent <a href="llms-full.txt">llms-full.txt</a> (the whole book, then the specification), or start it at <a href="llms.txt">llms.txt</a>, the index.</div>
    </aside>
  </div>
</section>
</main>
'''
    out += footer("", None)
    return out

# ---------------------------------------------------------------- write

for d in ("book", "std", "md"):
    shutil.rmtree(SITE_DIR / d, ignore_errors=True)
for i, pg in enumerate(pages):
    p = SITE_DIR / pg["url"]
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(book_page(i, pg))
    m = SITE_DIR / book.md_path(pg["src"])
    m.parent.mkdir(parents=True, exist_ok=True)
    m.write_text(pg["md"].rstrip() + "\n")
(SITE_DIR / "index.html").write_text(landing())

index = []
for pg in pages:
    index += book.search_entries(pg["url"], book.strip_tags(pg["h1"]), pg["body"], book.strip_tags(crumb(pg)))
(SITE_DIR / "search-index.js").write_text("window.LEASH_INDEX=" + json.dumps(index, ensure_ascii=False, separators=(",", ":")) + ";\n")

# ---- llms.txt and llms-full.txt
idx = ["# Leash", "",
       "> Leash (Leashlang) is a programming language for agent workflows. The program is the plan: the engine holds the order of the work and decides when a task is done; the agent (a language model) does the work inside each step. Runs are journaled, resumable and auditable.", "",
       "Everything an agent needs to write correct Leash programs is in [llms-full.txt](%s/llms-full.txt): the whole book, then the specification. Each page is also available on its own, as Markdown:" % SITE]
cur_part = object()
for pg in pages:
    part = pg["part"] or "The book"
    if part != cur_part:
        idx += ["", "## %s" % part, ""]; cur_part = part
    t = (pg["number"] + " " if pg["number"] and not re.match(r"^[A-Z]\.$", pg["number"]) else "") + pg["title"].replace("`", "")
    idx.append("- [%s](%s/%s)%s" % (t, SITE, book.md_path(pg["src"]), (": " + pg["line"]) if pg["line"] else ""))
idx += ["", "## Specification", "", "- [SPEC.md](%s/spec.md): the full specification of the language" % SITE,
        "", "## Optional", "", "- [Source and examples](https://github.com/nooticr/leash): the repository; `examples/` holds complete programs", ""]
(SITE_DIR / "llms.txt").write_text("\n".join(idx))

full = ["# Leash: the whole book in one file\n\nThis file holds every page of the Leash book in reading order, then the full specification (SPEC.md). Source: %s" % SITE]
for pg in pages:
    full.append("<!-- %s -->\n\n%s" % (book.md_path(pg["src"]), pg["md"].strip()))
if SPEC.exists():
    spec = SPEC.read_text()
    (SITE_DIR / "spec.md").write_text(spec)
    full.append("<!-- SPEC.md -->\n\n" + spec.strip())
(SITE_DIR / "llms-full.txt").write_text("\n\n".join(full) + "\n")
print("site: %d pages, search index %d entries, llms-full.txt %d bytes" % (len(pages), len(index), (SITE_DIR / "llms-full.txt").stat().st_size))
