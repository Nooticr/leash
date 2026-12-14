"""The syntax reference chapter, rendered from docs/src/reference.md."""
import re, html, subprocess
from lib import code, H, mdtext

def gh_slug(t):
    s = re.sub(r"<[^>]+>", "", t).strip().lower()
    s = re.sub(r"[^\w\- ]", "", s)
    return s.replace(" ", "-")

def render(md_text, prefix="ref-"):
    lines = md_text.split("\n")
    blocks, out, i = [], [], 0
    title, lede = "Syntax reference", ""
    seen = {}
    def ph(h):
        blocks.append(h); return "\n\nZZBLOCK%dZZ\n\n" % (len(blocks) - 1)
    while i < len(lines):
        ln = lines[i]
        m = re.match(r"^(\s*)```\s*([\w+-]*)", ln)
        if m:
            lang = m.group(2) or "text"; j = i + 1; buf = []
            while j < len(lines) and not re.match(r"^\s*```\s*$", lines[j]): buf.append(lines[j]); j += 1
            lg = {"leash": "leash", "sh": "bash", "bash": "bash", "shell": "bash", "console": "bash", "json": "json"}.get(lang, "text")
            label = {"leash": "leash", "bash": "shell", "json": "json"}.get(lg, "text")
            out.append(ph(code(label, lg, "\n".join(buf)))); i = j + 1; continue
        m = re.match(r"^(#{1,4})\s+(.*)$", ln)
        if m:
            lvl, t = len(m.group(1)), m.group(2).strip()
            if lvl == 1: title = re.sub(r"`", "", t); i += 1; continue
            base = gh_slug(t); n = seen.get(base, 0); seen[base] = n + 1
            sid = prefix + (base if n == 0 else "%s-%d" % (base, n))
            inner = inline_md(t)
            if lvl == 2: out.append(ph('<h3 id="%s"><a class="anchor" href="#%s">%s</a></h3>' % (sid, sid, inner)))
            else: out.append(ph('<h4 id="%s"><a class="anchor" href="#%s">%s</a></h4>' % (sid, sid, inner)))
            i += 1; continue
        out.append(ln); i += 1
    src = "\n".join(out)
    src = re.sub(r"\]\(#([^)]+)\)", lambda m: "](#%s%s)" % (prefix, m.group(1)), src)
    body = subprocess.run(["pandoc", "-f", "gfm", "-t", "html5", "--wrap=none"], input=src, capture_output=True, text=True, check=True).stdout
    body = re.sub(r"<p>ZZBLOCK(\d+)ZZ</p>", lambda m: blocks[int(m.group(1))], body)
    body = body.replace("<table>", '<div class="tablewrap"><table>').replace("</table>", "</table></div>")
    # the first paragraph becomes the chapter's lede
    m = re.match(r"\s*<p>(.*?)</p>", body, re.S)
    if m: lede_html, body = m.group(1), body[m.end():]
    else: lede_html = ""
    return title, lede_html, body

def inline_md(t):
    return subprocess.run(["pandoc", "-f", "gfm", "-t", "html5", "--wrap=none"], input=t, capture_output=True, text=True, check=True).stdout.strip().removeprefix("<p>").removesuffix("</p>")
