"""Builds the site: index.html, md/*.md, llms.txt, llms-full.txt and spec.md.

    python3 site/src/build.py

Needs pandoc for the syntax reference chapter (docs/src/reference.md).
"""
import sys, html
from pathlib import Path
sys.path.insert(0, str(__import__('pathlib').Path(__file__).resolve().parent))
from lib import *
from lib import COPY_ICON
import hero
from chapters import CH
import os, refchap
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
from pathlib import Path

REF = Path(os.environ.get("LEASH_REF", ROOT / "docs" / "src" / "reference.md"))
SPEC = Path(os.environ.get("LEASH_SPEC", ROOT / "SPEC.md"))
SITE = "https://nooticr.github.io/leash"
if REF.exists():
    ref_md = REF.read_text()
    t, lede_html, body = refchap.render(ref_md)
    CH.append(dict(id="reference", title=t, short="Syntax reference", lede="", lede_html=lede_html, body=body, md=ref_md))

OUT = str(HERE.parent / "index.html")
INSTALL = "curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh"

CHEV = '<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M5 8l5 5 5-5"/></svg>'
LOGO = '<svg viewBox="0 0 512 512" aria-hidden="true"><rect width="512" height="512" rx="112" fill="var(--coral)"/><path d="M140 120 V 352 H 268" fill="none" stroke="#fff8ee" stroke-width="60" stroke-linecap="round" stroke-linejoin="round"/><circle cx="344" cy="352" r="54" fill="none" stroke="#fff8ee" stroke-width="36"/></svg>'

def nav_html():
    o = []
    for i, c in enumerate(CH):
        import re
        subs = re.findall(r'<h3 id="([^"]+)"><a class="anchor" href="#[^"]+">(.*?)</a></h3>', c["body"])
        on = "".join('<li><a href="#%s">%s</a></li>' % (sid, re.sub(r"<[^>]+>", "", t).strip()) for sid, t in subs)
        o.append('<li><a href="#%s" data-ch="%s" data-label="%02d  %s"><span class="no">%02d</span><span>%s</span></a><ul class="onpage">%s</ul></li>' % (c["id"], c["id"], i + 1, html.escape(c["short"]), i + 1, html.escape(c["short"]), on))
    return "".join(o)

def chapters_html():
    o = []
    for i, c in enumerate(CH):
        prev = CH[i - 1] if i else None
        nxt = CH[i + 1] if i + 1 < len(CH) else None
        pg = '<nav class="pager" aria-label="Chapter navigation">'
        pg += ('<a class="prev" href="#%s" rel="prev"><small>Previous · %02d</small><b>%s</b></a>' % (prev["id"], i, html.escape(prev["short"]))) if prev else '<span class="gap"></span>'
        pg += ('<a class="next" href="#%s" rel="next"><small>Next · %02d</small><b>%s</b></a>' % (nxt["id"], i + 2, html.escape(nxt["short"]))) if nxt else '<a class="next" href="#top"><small>End of the guide</small><b>Back to the poster</b></a>'
        pg += "</nav>"
        tools = ('<div class="mdtools"><button type="button" class="mdcopy" data-copy-md="%s" aria-label="Copy this chapter as Markdown">%s<span class="t">Copy as Markdown</span></button>'
                 '<a class="mdlink" href="md/%s.md">%s.md</a></div>') % (c["id"], COPY_ICON, c["id"], c["id"])
        ld = ('<p class="lead">%s</p>' % c["lede_html"]) if c.get("lede_html") else lead(c["lede"])
        o.append('<section class="chapter" id="%s" data-no="%02d" aria-labelledby="%s-h"><div class="chap-no">Chapter %02d</div><h2 id="%s-h" data-title="%s">%s</h2>%s%s%s%s</section>' % (
            c["id"], i + 1, c["id"], i + 1, c["id"], html.escape(c["short"]), html.escape(c["title"]), tools, ld, c["body"], pg))
        o.append('<script type="text/markdown" id="md-%s">%s</script>' % (c["id"], c["md"].replace("</", "<\\/")))
    return "".join(o)

PROMISES = [
 ("The order is fixed before anything runs.", "A program compiles to a plan in which every step has an address (<code>1.2[3].1</code>). The plan has a fingerprint, and a run refuses to continue on a program whose plan changed."),
 ("A task is done when its checks pass.", "A result must have the declared type and satisfy every <code>ensure</code>. The compiler refuses a task written out with no <code>ensure</code>."),
 ("Nothing is skipped without a person knowing.", "A failure retries, then notifies or asks a declared role. The compiler refuses an <code>on fail</code> that tells nobody."),
 ("A run survives a crash.", "Every event goes to an append-only journal. Resuming walks the plan again and skips what the journal already holds."),
 ("A finished run can be proved.", "<code>leash audit</code> reads a journal against the plan and says whether every step was played, in order."),
]

def page():
    promises = "".join('<li><span class="pn">%02d</span><h3>%s</h3><p>%s</p></li>' % (i + 1, t, d) for i, (t, d) in enumerate(PROMISES))
    return f'''<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Leash: a workflow language for agents</title>
<meta name="claude:search" content="Leash is a programming language for agent workflows, made by Nooticr. The engine holds the order of the work and decides when a task is done; the agent never does. This page has the illustrated overview and the whole field guide: install, quick start, agents, tasks, tools, workflows, people, teams, failures, tests, deployment and the CLI.">
<meta name="description" content="Leash is a workflow language for LLM agents. The program is the plan. A task is done when its checks pass.">
<meta name="color-scheme" content="dark light">
<script>try{{var t=localStorage.getItem('leash-theme');if(t==='dark'||t==='light')document.documentElement.setAttribute('data-theme',t)}}catch(e){{}}</script>
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Ccircle cx='16' cy='16' r='15' fill='%23ff6b4a'/%3E%3Ccircle cx='24' cy='11' r='3' fill='%230f1a2e'/%3E%3C/svg%3E">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Fraunces:ital,opsz,wght,SOFT@0,9..144,400..700,0..100;1,9..144,400..600,0..100&family=Inter:wght@400;500;600&family=JetBrains+Mono:wght@400;500;600&display=swap" rel="stylesheet">
<link rel="icon" href="logo.svg" type="image/svg+xml">
<link rel="icon" href="logo.png" type="image/png">
<link rel="stylesheet" href="style.css">
</head>
<body id="top">
<a class="skip" href="#guide">Skip to the field guide</a>
<header class="topbar">
  <a class="brand" href="#top" aria-label="Leash, top of page">{LOGO}<span>Leash</span></a>
  <nav class="topnav" aria-label="Site"><a href="#promises">Why</a><a href="#example">Example</a><a href="#guide">Field guide</a><a href="#reference">Syntax</a><a href="#cli">CLI</a><a href="llms.txt">llms.txt</a></nav>
  <div class="search" role="search">
    <svg class="ico" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="9" cy="9" r="6"/><path d="M14 14l4 4"/></svg>
    <input id="q" type="search" placeholder="Search the guide  ( / )" aria-label="Search the field guide" autocomplete="off" spellcheck="false" role="combobox" aria-expanded="false" aria-controls="results" aria-autocomplete="list">
    <div id="results" class="results" role="listbox" aria-label="Search results"></div>
  </div>
  <button id="theme" class="iconbtn themeico" type="button" aria-label="Switch theme"><svg class="moon-i" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path d="M16 12.5A7 7 0 0 1 7.5 4a7 7 0 1 0 8.5 8.5z"/></svg><svg class="sun" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><circle cx="10" cy="10" r="3.5"/><path d="M10 2v2M10 16v2M2 10h2M16 10h2M4.3 4.3l1.4 1.4M14.3 14.3l1.4 1.4M4.3 15.7l1.4-1.4M14.3 5.7l1.4-1.4"/></svg></button>
</header>

<main id="main">
<section class="hero" aria-labelledby="h1">
  <div class="hero-text">
    <div class="eyebrow">Leashlang, by Nooticr</div>
    <h1 class="title" id="h1">A programming language for <em>agent workflows.</em></h1>
    <p class="lede"><strong>The engine holds the order of the work and decides when a task is done. The agent never does.</strong> The program is the plan, and the agent does the work inside each step.</p>
    <div class="cta">
      <a class="btn solid" href="#quick-start">Quick start</a>
      <a class="btn ghost" href="#guide">Read the field guide</a>
    </div>
  </div>
  <div class="scene">{hero.hero_svg()}
    <aside class="trailhead" aria-labelledby="th-h">
      <div class="th-top"><span class="th-k" id="th-h">Start the trail</span><span class="badge">Linux x86_64</span></div>
      <div class="mini"><span class="th-p" aria-hidden="true">$</span><code id="hero-cmd"><span class="l1">curl --proto '=https' --tlsv1.2 -sSf</span> <span class="l2">https://nooticr.github.io/<wbr>leash/<wbr>install.sh | sh</span></code><button class="cp" type="button" data-copy="hero-cmd" aria-label="Copy the install command"><span class="t">Copy</span></button></div>
      <div class="th-foot"><span>macOS and Windows soon: <a href="#from-source">build from source</a></span><a class="th-gh" href="https://github.com/nooticr/leash">GitHub <span aria-hidden="true">&#8599;</span></a></div>
    </aside>
  </div>
  {hero.legend()}
  <p class="scene-note">fixed plan &middot; examples/welcome &middot; fingerprint 76222b476381</p>
</section>

<section class="band" id="promises" aria-labelledby="pr-h">
  <div class="wrap">
    <h2 id="pr-h">Five promises, kept by the engine</h2>
    <p class="sub">An agent that is given a list of steps will skip one, stop early, or say &ldquo;done&rdquo; when it is not. A longer prompt does not fix that: the model is still the one holding the list. In Leash the list is the program.</p>
    <ol class="promises" style="list-style:none">{promises}</ol>
    <p class="sub" style="margin-top:26px">What it does not promise: that the model is clever. A model that cannot meet a check fails the task, loudly, and a person is told. The guarantee is that this is never mistaken for success.</p>
  </div>
</section>

<section class="band" id="example" aria-labelledby="ex-h">
  <div class="wrap split">
    <div>
      <h2 id="ex-h">A small program, read in order</h2>
      <p class="sub">A model, the agent that runs it, a tool and a task, and <code>main</code>. This is <code>examples/start</code>, which runs on a 0.5B model on a laptop.</p>
      <ol class="steps">
        <li><b>The task says what &ldquo;done&rdquo; means.</b>Four <code>ensure</code> lines. The engine refuses anything else.</li>
        <li><b>A refusal says what was measured.</b>If the note runs to 60 words, the model is told so and tries again.</li>
        <li><b>Nothing ends in silence.</b>After two more refusals, the owner is told.</li>
      </ol>
      <p style="margin-top:22px"><a class="btn ghost" href="#tasks">How tasks work</a></p>
    </div>
    <div>{code("examples/start/main.leash", "leash", """// 1. The model: fetched once, then read from a cache on this machine.
let model = await hub::text::qwen_0_5b

// 2. The agent that runs it.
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

// 3. A tool and a task. The task says what "done" means.
use tools { word_count }
use roles { owner }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  tools: [word_count]
  ensure note.contains(name)               else "the note names the person"
  ensure note.contains(company)            else "it names the company"
  ensure note.words <= 30                  else "at most thirty words"
  ensure note.lower.contains("welcome")    else "it welcomes them"
}

// 4. What `leash run` plays.
main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: here(company)

  run welcome(name, company) -> note
  ensure note.exists
  return note
}""")}</div>
  </div>
</section>

<div class="guide-head" id="guide-top"><div class="wrap">
  <div class="eyebrow">Field guide</div>
  <h2>{len(CH)} chapters, in the order you meet them</h2>
  <p>Every snippet comes from <code>SPEC.md</code>, the README or <code>examples/</code>. The last chapter is the <a href="#reference">syntax reference</a>: every construct, what it means, and a checked example. Press <kbd>/</kbd> to search headings and text.</p>
  <aside class="agents" aria-labelledby="ag-h">
    <div><b id="ag-h">Teaching Leash to an agent?</b> Every chapter is also plain Markdown. Give an agent <a href="llms-full.txt">llms-full.txt</a> (the guide, the syntax reference and the full specification in one file), or start it at <a href="llms.txt">llms.txt</a>, the index.</div>
    <button type="button" class="mdcopy" data-copy-md="all" aria-label="Copy the whole guide as Markdown">{COPY_ICON}<span class="t">Copy the whole guide</span></button>
  </aside>
</div></div>

<div class="guide" id="guide">
  <div class="chapbar">
    <button id="chapbtn" type="button" aria-expanded="false" aria-controls="chapnav"><span>Chapter <span class="cur" id="chapcur">Field guide</span></span>{CHEV}</button>
    <nav class="chapnav" id="chapnav" aria-label="Chapters">
      <div class="chapnav-title">Chapters</div>
      <ol>{nav_html()}</ol>
    </nav>
  </div>
  <div class="guide-main">{chapters_html()}</div>
</div>
</main>

<footer class="site"><div class="wrap">
  <p><b>Leash</b> (Leashlang), by Nooticr. Renamed from Spina. The reference is <code>SPEC.md</code> in the repository, and every command is in <a href="#cli">the CLI chapter</a>.</p>
  <p><a href="#top">Back to the top</a></p>
</div></footer>
<script src="app.js"></script>
</body>
</html>
'''
html_out = page()
open(OUT, "w").write(html_out)
print("wrote", OUT, len(html_out))

# ---- the Markdown copies, for people and agents
D = Path(OUT).parent
(D / "md").mkdir(exist_ok=True)
for c in CH:
    (D / "md" / (c["id"] + ".md")).write_text(c["md"].rstrip() + "\n")
guide = "\n\n".join(c["md"].rstrip() for c in CH if c["id"] != "reference")
idx = ["# Leash", "",
       "> Leash (Leashlang) is a programming language for agent workflows. The program is the plan: the engine holds the order of the work and decides when a task is done; the agent (a language model) does the work inside each step. Runs are journaled, resumable and auditable.", "",
       "Everything an agent needs to write correct Leash programs is in [llms-full.txt](%s/llms-full.txt). Each part is also available on its own:" % SITE, "",
       "## Guide", ""]
for c in CH:
    if c["id"] != "reference":
        idx.append("- [%s](%s/md/%s.md): %s" % (c["title"], SITE, c["id"], refchap.re.sub(r"`", "", c["lede"])))
idx += ["", "## Reference", ""]
if any(c["id"] == "reference" for c in CH):
    idx.append("- [Syntax reference](%s/md/reference.md): every construct of the language, its meaning, and a checked example" % SITE)
idx.append("- [Specification](%s/spec.md): the full specification, SPEC.md" % SITE)
idx += ["", "## Optional", "", "- [Source and examples](https://github.com/nooticr/leash): the repository; `examples/` holds complete programs", ""]
(D / "llms.txt").write_text("\n".join(idx))
full = ["# Leash: everything in one file", "",
        "This file holds the guide, the syntax reference and the full specification of Leash. Source: %s" % SITE, ""]
full.append("# Part 1. Guide\n\n" + guide)
for c in CH:
    if c["id"] == "reference":
        full.append("# Part 2. Syntax reference\n\n" + c["md"].split("\n", 1)[1].lstrip() if c["md"].startswith("# ") else c["md"])
if SPEC.exists():
    spec = SPEC.read_text()
    (D / "spec.md").write_text(spec)
    full.append("# Part 3. Specification\n\n" + (spec.split("\n", 1)[1].lstrip() if spec.startswith("# ") else spec))
(D / "llms-full.txt").write_text("\n\n".join(full).rstrip() + "\n")
print("markdown:", len(CH), "chapters, llms-full.txt", (D / "llms-full.txt").stat().st_size, "bytes")
