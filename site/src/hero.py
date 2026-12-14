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
    ("agent", "Agent", "a model, by provider", "#agents", (170, 398), "The agent: a model behind a provider. Go to Agents and models."),
    ("task", "Task", "a goal and its tools", "#tasks", (395, 336), "The task: a goal, tools and checks. Go to Tasks and ensure."),
    ("ensure", "Ensure", "the checks say done", "#ensure", (625, 398), "The ensure check: the engine decides when a task is done. Go to ensure."),
    ("ask", "Ask owner", "a person says yes", "#ask", (855, 326), "Ask owner: a person approves. Go to Asking a person."),
    ("audit", "Audit", "was the plan played?", "#audit", (1075, 392), "Audit: the proof that every step was played. Go to the audit."),
]

def figure(cls="", owner=False):
    if owner:
        return ('<g class="bob"><circle class="fig-head" cx="0" cy="-40" r="9"/><circle class="fig-eye" cx="3" cy="-41" r="1.6"/>'
                '<path class="owner-coat" d="M-11 -30 h22 l4 30 h-30 z"/>'
                '<g class="hand"><path d="M9 -24 L26 -46" stroke="var(--ink)" stroke-width="5" stroke-linecap="round"/><circle cx="27" cy="-48" r="4" class="fig-head"/></g></g>')
    return ('<g class="bob %s"><line x1="0" y1="-48" x2="0" y2="-41" stroke="var(--coral)" stroke-width="2"/><circle cx="0" cy="-50" r="2.6" class="fig-coat"/>'
            '<rect class="fig-head" x="-8" y="-42" width="16" height="13" rx="5"/><circle class="fig-eye" cx="-3" cy="-36" r="1.7"/><circle class="fig-eye" cx="3.2" cy="-36" r="1.7"/>'
            '<path class="fig-coat" d="M-9 -27 h18 l3 22 h-24 z"/><rect x="-8" y="-5" width="5" height="6" rx="2" class="fig-body"/><rect x="3" y="-5" width="5" height="6" rx="2" class="fig-body"/></g>' % cls)

def hero_svg():
    random.seed(11)
    pts = [(-30, 420)] + [s[4] for s in STATIONS] + [(1240, 350)]
    path = catmull(pts)
    o = []
    o.append('<svg viewBox="0 0 1200 540" role="group" aria-labelledby="scene-t scene-d" xmlns="http://www.w3.org/2000/svg">')
    o.append('<title id="scene-t">A leash runs along a fixed path through five stations</title>')
    o.append('<desc id="scene-d">Agent, task, ensure, ask owner, audit. Small agent figures walk the line. One stands at the ensure gate where a check failed, and a person at the next station is asked to approve.</desc>')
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
    o.append('<g aria-hidden="true" transform="translate(%d %d)">%s<g transform="translate(30 -52)"><rect class="bubble bubble-ok" x="0" y="-18" width="92" height="26" rx="13"/><text class="bubble-ok-t" x="46" y="0" text-anchor="middle">approve ✓</text></g></g>' % (ax + 42, ay + 2, figure(owner=True)))
    # walkers
    o.append('<g id="walkA" aria-hidden="true">%s</g>' % figure())
    o.append('<g id="walkB" aria-hidden="true">%s<g transform="translate(-10 -78)"><rect class="bubble" x="-176" y="-18" width="176" height="30" rx="14"/><text class="bubble-t" x="-88" y="2" text-anchor="middle">✗ note.words &lt;= 40</text></g></g>' % figure())
    o.append('</svg>')
    return "".join(o)

def legend():
    li = []
    for i, (k, t, sub, href, _, label) in enumerate(STATIONS):
        li.append('<li><a href="%s"><span class="n">%d</span><span><b>%s</b><small>%s</small></span></a></li>' % (href, i + 1, t, sub))
    return '<ol class="legend" aria-label="The five stations">%s</ol>' % "".join(li)
