"""Leash syntax highlighting, and the code block of the landing page."""
import re, html

KW = set("""agent task workflow main ensure goal tools tool provider on fail retry notify abort escalate to ask use roles type enum fn rule let return run for in parallel isolated as yield repeat up until if else match test expect returns answer then policy approve gate limit api signal emit team metric target post wait where timeout queue lock hold held shared within add defer close notes note start await spawn schedule every cron zone watch follow from access autonomy eval cases times score at least when call say import public check judge explore pick fix requires once expose with decide backoff anyway given later cancel impl trait self true false none unlimited verified only keep redact per most open against ready gather skip by reads example""".split())

TOK = re.compile(r'''(?P<c>//[^\n]*)|(?P<s3>"""[\s\S]*?""")|(?P<s>"(?:[^"\\\n]|\\.)*")|(?P<n>\b\d[\w.:\-]*\b)|(?P<w>[A-Za-z_][A-Za-z0-9_]*)''')
BTOK = re.compile(r'''(?P<c>(?:^|(?<=\s))#[^\n]*)|(?P<s>"(?:[^"\\\n]|\\.)*"|'[^'\n]*')|(?P<w>\bleash\b|\bcargo\b|\bcurl\b|\bdocker\b)''')

def hl(text, lang):
    if lang in ("out", "text", "json"):
        if lang == "json":
            return _json(text)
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

def code(label, lang, text):
    text = text.strip("\n")
    return (('<div class="code"><div class="code-bar"><span class="lbl">%s</span>'
            '<button type="button" class="copy" data-copy="prev" aria-label="Copy code: %s">%s<span class="t">Copy</span></button></div>'
            '<pre tabindex="0"><code>%s</code></pre></div>') % (html.escape(label), html.escape(label, quote=True), COPY_ICON, hl(text, lang)))
