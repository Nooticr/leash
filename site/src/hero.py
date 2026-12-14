import random, html

def catmull(pts):
    d = "M%.1f %.1f" % pts[0]
    for i in range(len(pts) - 1):
        p0 = pts[i - 1] if i > 0 else pts[i]
        p1, p2 = pts[i], pts[i + 1]
        p3 = pts[i + 2] if i + 2 < len(pts) else pts[i + 1]
        c1 = (p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6)
        c2 = (p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6)
        d += " C%.1f %.1f %.1f %.1f %.1f %.1f" % (c1 + c2 + p2)
    return d

STATIONS = [
    ("agent", "Agent", "a model, by provider", "book/ch05-00-agents.html", (170, 398), "The agent: a model behind a provider. Read Agents and models."),
    ("task", "Task", "a goal and its tools", "book/ch06-01-tasks.html", (395, 336), "The task: a goal, tools and checks. Read Tasks."),
    ("ensure", "Ensure", "the checks say done", "book/ch06-02-ensure.html", (625, 398), "The ensure check: the engine decides when a task is done. Read ensure: what done means."),
    ("ask", "Ask owner", "a person says yes", "book/ch09-01-ask.html", (855, 326), "Ask owner: a person approves. Read Roles and ask."),
    ("audit", "Audit", "was the plan played?", "book/ch15-01-runs.html", (1075, 392), "Audit: the proof that every step was played. Read Runs and journals."),
]

def droid(state="ok", chip=False):
    """A small hovering droid on a tether. state: ok (teal eye) or refused (coral eye)."""
    o = ['<g class="droid %s" transform="scale(1.2)">' % state,
         '<ellipse class="d-shadow" cx="0" cy="1" rx="14" ry="3.2"/>',
         '<path class="d-tether" d="M-8 -17 C -16 -12, -17 -5, -13 0"/>',
         '<g class="d-float"><g class="d-tilt">',
         '<ellipse class="d-thrust" cx="0" cy="-9" rx="8" ry="2.6"/>',
         '<path class="d-body" d="M-10.5 -31 h21 a4 4 0 0 1 4 4.6 l-2.2 12.4 a6 6 0 0 1 -5.9 5 h-12.8 a6 6 0 0 1 -5.9 -5 l-2.2 -12.4 a4 4 0 0 1 4 -4.6 z"/>',
         '<path class="d-shine" d="M-9 -28 h6 l-1.6 12 h-3 z"/>',
         '<rect class="d-chest" x="-4.5" y="-24" width="9" height="3" rx="1.5"/>',
         '<line class="d-ant" x1="0" y1="-53" x2="0" y2="-59"/><circle class="d-tip" cx="0" cy="-60.5" r="2.4"/>',
         '<rect class="d-head" x="-14" y="-54" width="28" height="21" rx="10"/>',
         '<rect class="d-visor" x="-10.5" y="-49" width="21" height="10.5" rx="5.25"/>',
         '<rect class="d-eye" x="-6.5" y="-45.6" width="13" height="3.8" rx="1.9"/>',
         '</g></g>']
    o.append('</g>')
    if chip:
        o.append('<g class="d-chip" transform="translate(0 30)"><rect id="chipA-bg" x="-50" y="-13" width="100" height="24" rx="12"/><text id="chipA" x="0" y="3.5" text-anchor="middle"></text></g>')
    return "".join(o)

def person():
    """The owner: a person holding a tablet with an approve button."""
    return ('<g class="person">'
            '<ellipse class="d-shadow" cx="0" cy="1" rx="17" ry="3.4"/>'
            '<path class="p-body" d="M-17 0 v-11 a17 15 0 0 1 34 0 v11 z"/>'
            '<path class="p-collar" d="M-6 -25 l6 7 l6 -7"/>'
            '<circle class="p-head" cx="0" cy="-37" r="10"/>'
            '<path class="p-hair" d="M-10.2 -38 a10.2 10.2 0 0 1 20.4 -1.6 c-5 -1 -9 -4 -11 -7.5 c-2 3 -5 6 -9.4 9.1 z"/>'
            '<g class="p-tab" transform="translate(10 -21) rotate(-14)"><rect x="0" y="-1" width="15" height="19" rx="3"/><rect class="p-ok" x="3" y="9" width="9" height="5" rx="2.5"/></g>'
            '</g>')

def hero_svg():
    random.seed(11)
    pts = [(-30, 420)] + [s[4] for s in STATIONS] + [(1240, 350)]
    path = catmull(pts)
    o = []
    o.append('<svg viewBox="0 0 1200 540" role="group" aria-labelledby="scene-t scene-d" xmlns="http://www.w3.org/2000/svg">')
    o.append('<title id="scene-t">A leash runs along a fixed path through five stations</title>')
    o.append('<desc id="scene-d">Agent, task, ensure, ask owner, audit. Small hovering droids, each on a tether, move along the line. One stands at the ensure gate where a check failed, and a person at the next station is asked to approve.</desc>')
    # stars
    for i in range(46):
        x = random.uniform(10, 1190); y = random.uniform(8, 190)
        r = random.choice([1, 1.2, 1.6, 2])
        if x < 700 or (x < 800 and y > 20): continue
        extra = ' class="star twinkle" style="animation-delay:%.1fs"' % random.uniform(0, 4) if i % 3 == 0 else ' class="star" opacity=".7"'
        o.append('<circle%s cx="%.0f" cy="%.0f" r="%s"/>' % (extra, x, y, r))
    o.append('')
    # hills
    o.append('<path class="hill1" d="M0 300 C120 240 230 250 340 285 C470 325 560 230 700 240 C830 250 930 320 1060 280 C1130 258 1170 262 1200 270 V540 H0 Z"/>')
    # pines
    for x, y, s in [(70, 290, 1), (104, 296, .8), (760, 247, 1.1), (792, 252, .8), (1128, 266, 1), (1160, 268, .75)]:
        o.append('<path class="hill2" d="M%d %d l%d %d h%d z M%d %d l%d %d h%d z"/>' % (x, y - 46 * s, -14 * s, 30 * s, 28 * s, x, y - 28 * s, -18 * s, 28 * s, 36 * s))
    o.append('<path class="hill2" d="M0 372 C140 330 260 352 380 340 C520 326 600 380 740 372 C880 362 960 318 1090 340 C1150 350 1180 352 1200 346 V540 H0 Z"/>')
    o.append('<path class="rope-under" d="%s" transform="translate(0 6)"/>' % path)
    o.append('<path id="rope" class="rope" d="%s"/>' % path)
    o.append('<path class="hill3" d="M0 470 C200 440 380 486 600 468 C820 450 1000 476 1200 452 V540 H0 Z"/>')
    # stations
    for i, (k, title, sub, href, (x, y), label) in enumerate(STATIONS):
        ty = y - 176
        w = max(len(title) * 14.5, len(sub) * 9.2) + 28
        o.append('<a class="st-a" href="%s" data-k="%s" data-x="%d" data-y="%d" aria-label="%s">' % (href, k, x, y, html.escape(label)))
        o.append('<line x1="%d" y1="%d" x2="%d" y2="%d" stroke="var(--coral)" stroke-width="3"/>' % (x, y, x, y - 78))
        o.append('<rect class="st-tag" x="%.0f" y="%d" width="%.0f" height="62" rx="12"/>' % (x - w / 2, ty - 26, w))
        o.append('<text class="st-label" x="%d" y="%d" text-anchor="middle">%s</text>' % (x, ty + 2, title))
        o.append('<text class="st-sub" x="%d" y="%d" text-anchor="middle">%s</text>' % (x, ty + 26, sub))
        o.append('<circle class="st-ring" cx="%d" cy="%d" r="%d"/><text class="st-num" x="%d" y="%d">%d</text>' % (x, y - 100, 26, x, y - 100, i + 1))
        o.append('<circle cx="%d" cy="%d" r="74" fill="transparent"/>' % (x, y - 70))
        o.append('</a>')
    # ensure gate
    gx, gy = STATIONS[2][4]
    o.append('<g aria-hidden="true"><line class="gate-arm" x1="%d" y1="%d" x2="%d" y2="%d" stroke-width="9"/><line x1="%d" y1="%d" x2="%d" y2="%d" stroke="var(--coral)" stroke-width="9" stroke-dasharray="7 7"/></g>' % (gx - 14, gy + 4, gx - 14, gy - 50, gx - 14, gy + 4, gx - 14, gy - 50))
    # owner at ask station
    ax, ay = STATIONS[3][4]
    o.append('<g aria-hidden="true" transform="translate(%d %d)">%s<g transform="translate(26 -58)"><rect class="bubble bubble-ok" x="0" y="-18" width="92" height="26" rx="13"/><text class="bubble-ok-t" x="46" y="0" text-anchor="middle">approve ✓</text></g></g>' % (ax + 44, ay + 4, person()))
    # walkers
    o.append('<g id="walkA" aria-hidden="true">%s</g>' % droid("ok", chip=True))
    o.append('<g id="walkB" aria-hidden="true">%s<g transform="translate(-14 -86)"><g class="b-bubble"><rect class="bubble" x="-176" y="-18" width="176" height="30" rx="14"/><text class="bubble-t" x="-88" y="2" text-anchor="middle">✗ note.words &lt;= 40</text></g></g></g>' % droid("refused"))
    o.append('</svg>')
    return "".join(o)

def legend():
    li = []
    for i, (k, t, sub, href, _, label) in enumerate(STATIONS):
        li.append('<li><a href="%s"><span class="n">%d</span><span><b>%s</b><small>%s</small></span></a></li>' % (href, i + 1, t, sub))
    return '<ol class="legend" aria-label="The five stations">%s</ol>' % "".join(li)
