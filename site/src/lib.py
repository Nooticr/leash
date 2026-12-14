import re, html

class H(str):
    """HTML that also carries its Markdown form."""
    def __new__(cls, h, md=""):
        o = str.__new__(cls, h); o.md = md; return o

def mdtext(s):
    # the guide's inline syntax is Markdown already; drop any HTML tags it holds
    s = re.sub(r'<span class="badge">([^<]*)</span>', r'(\1)', s)
    return re.sub(r"<[^>]+>", "", s)

KW = set("""agent task workflow main ensure goal tools tool provider on fail retry notify abort escalate to ask use roles type enum fn rule let return run for in parallel isolated as yield repeat up until if else match test expect returns answer then policy approve gate limit api signal emit team metric target post wait where timeout queue add defer close notes note start await spawn schedule every cron zone watch follow from access autonomy eval cases times score at least when call say import public check judge explore pick fix requires once expose with decide backoff anyway given later cancel impl trait self true false none unlimited verified only keep redact per most open against ready gather skip by reads example""".split())

TOK = re.compile(r'''(?P<c>//[^\n]*)|(?P<s3>"""[\s\S]*?""")|(?P<s>"(?:[^"\\\n]|\\.)*")|(?P<n>\b\d[\w.:\-]*\b)|(?P<w>[A-Za-z_][A-Za-z0-9_]*)''')
BTOK = re.compile(r'''(?P<c>(?:^|(?<=\s))#[^\n]*)|(?P<s>"(?:[^"\\\n]|\\.)*"|'[^'\n]*')|(?P<w>\bleash\b|\bcargo\b|\bcurl\b|\bdocker\b)''')

def hl(text, lang):
    if lang in ("out", "text", "json"):
        if lang == "json":
            return re.sub(r'("(?:[^"\\\n]|\\.)*")', lambda m: '<span class="t-s">%s</span>' % html.escape(m.group(1)), html.escape(text, quote=False)).replace("&quot;", '"') if False else _json(text)
        return html.escape(text, quote=False)
    out = []; pos = 0
    rx = BTOK if lang == "bash" else TOK
    for m in rx.finditer(text):
        out.append(html.escape(text[pos:m.start()], quote=False))
        g = m.lastgroup; t = html.escape(m.group(), quote=False)
        if g == "c": out.append('<span class="t-c">%s</span>' % t)
        elif g in ("s", "s3"): out.append('<span class="t-s">%s</span>' % t)
        elif g == "n": out.append('<span class="t-n">%s</span>' % t)
        elif g == "w":
            w = m.group()
            if lang == "bash": out.append('<span class="t-p">%s</span>' % t)
            elif w in KW: out.append('<span class="t-k">%s</span>' % t)
            elif w[0].isupper() and w not in ("USD",): out.append('<span class="t-t">%s</span>' % t)
            else: out.append(t)
        pos = m.end()
    out.append(html.escape(text[pos:], quote=False))
    return "".join(out)

def _json(text):
    out = []; pos = 0
    for m in re.finditer(r'"(?:[^"\\\n]|\\.)*"', text):
        out.append(html.escape(text[pos:m.start()], quote=False))
        out.append('<span class="t-s">%s</span>' % html.escape(m.group(), quote=False)); pos = m.end()
    out.append(html.escape(text[pos:], quote=False)); return "".join(out)

COPY_ICON = '<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><rect x="7" y="7" width="10" height="10" rx="2"/><path d="M13 7V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h2"/></svg>'

_n = [0]
def code(label, lang, text):
    text = text.strip("\n")
    _n[0] += 1
    fence = "```"
    mdlang = {"leash": "leash", "bash": "sh", "json": "json"}.get(lang, "text")
    md = "%s%s\n%s\n%s" % (fence, mdlang, text, fence)
    if label and label not in ("shell",): md = "_%s_\n\n%s" % (mdtext(label), md)
    return H(('<div class="code"><div class="code-bar"><span class="lbl">%s</span>'
            '<button type="button" class="copy" data-copy="prev" aria-label="Copy code: %s">%s<span class="t">Copy</span></button></div>'
            '<pre tabindex="0"><code>%s</code></pre></div>') % (html.escape(label), html.escape(label, quote=True), COPY_ICON, hl(text, lang)), md)

def inline(s):
    # `code`, **bold**, [text](#id)
    parts = s.split("`")
    out = []
    for i, seg in enumerate(parts):
        if i % 2: out.append("<code>%s</code>" % html.escape(seg, quote=False))
        else:
            seg = re.sub(r'\*\*(.+?)\*\*', r'<b>\1</b>', seg)
            seg = re.sub(r'\[([^\]]+)\]\((#[^)]+|[^)]+)\)', r'<a href="\2">\1</a>', seg)
            out.append(seg)
    return "".join(out)

def p(s): return H("<p>%s</p>" % inline(s), mdtext(s))
def lead(s): return H('<p class="lead">%s</p>' % inline(s), mdtext(s))
def ul(items): return H("<ul>%s</ul>" % "".join("<li>%s</li>" % inline(i) for i in items), "\n".join("- " + mdtext(i) for i in items))
def ol(items): return H("<ol>%s</ol>" % "".join("<li>%s</li>" % inline(i) for i in items), "\n".join("%d. %s" % (n + 1, mdtext(i)) for n, i in enumerate(items)))
def note(s): return H('<div class="note">%s</div>' % "".join(p(x) for x in s.split("\n\n")), "\n>\n".join("> " + mdtext(x) for x in s.split("\n\n")))
def rows(items, cls=""):
    o = ['<dl class="rows %s">' % cls]
    for it in items:
        k, v = it[0], it[1]
        meta = it[2] if len(it) > 2 else ""
        o.append('<div class="row"><dt>%s</dt><dd>%s%s</dd></div>' % (inline("`%s`" % k) if not k.startswith("<") else k, inline(v), ('<span class="meta">%s</span>' % inline(meta)) if meta else ""))
    o.append("</dl>")
    md = []
    for it in items:
        k, v = it[0], it[1]
        meta = it[2] if len(it) > 2 else ""
        key = mdtext(k) if k.startswith("<") else "`%s`" % k
        md.append("- %s: %s%s" % (key, mdtext(v), (" (%s)" % mdtext(meta)) if meta else ""))
    return H("".join(o), "\n".join(md))
def h3(id_, text): return H('<h3 id="%s"><a class="anchor" href="#%s">%s</a></h3>' % (id_, id_, inline(text)), "### " + mdtext(text))
def fig(svg, caption, wide=False):
    return H('<figure class="fig%s">%s<figcaption>%s</figcaption></figure>' % (" fig-wide" if wide else "", svg, inline(caption)), "_Diagram: %s_" % mdtext(caption))
