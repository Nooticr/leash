ARROW = '<defs><marker id="%s" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="var(--coral)"/></marker></defs>'

def svg(vb, title, body, mid):
    return '<svg viewBox="%s" role="img" aria-label="%s" xmlns="http://www.w3.org/2000/svg">%s%s</svg>' % (vb, title, ARROW % mid, body)

def ensure_loop():
    m = "ah1"
    b = '''
<rect class="dg-box" x="10" y="50" width="130" height="58" rx="12"/><text class="dg-t" x="75" y="76" text-anchor="middle">Task</text><text class="dg-s" x="75" y="95" text-anchor="middle">goal · tools</text>
<rect class="dg-box" x="190" y="50" width="130" height="58" rx="12"/><text class="dg-t" x="255" y="76" text-anchor="middle">Agent</text><text class="dg-s" x="255" y="95" text-anchor="middle">works inside a step</text>
<rect class="dg-hot" x="370" y="50" width="150" height="58" rx="12"/><text class="dg-t" x="445" y="76" text-anchor="middle">ensure</text><text class="dg-s" x="445" y="95" text-anchor="middle">run by the engine</text>
<rect class="dg-done" x="580" y="50" width="150" height="58" rx="12"/><text class="dg-t" x="655" y="76" text-anchor="middle">Done</text><text class="dg-s" x="655" y="95" text-anchor="middle">result handed on</text>
<path class="dg-coral" d="M140 79 H186" marker-end="url(#%(m)s)"/><path class="dg-coral" d="M320 79 H366" marker-end="url(#%(m)s)"/><path class="dg-coral" d="M520 79 H576" marker-end="url(#%(m)s)"/>
<text class="dg-c" x="548" y="70" text-anchor="middle">all hold</text>
<path class="dg-dash" d="M410 108 V160 H270 V112" marker-end="url(#%(m)s)"/>
<text class="dg-m" x="340" y="152" text-anchor="middle">refused: told what was measured</text>
<path class="dg-line" d="M520 108 V186" marker-end="url(#%(m)s)"/>
<text class="dg-s" x="530" y="140">tries spent</text>
<rect class="dg-box" x="400" y="190" width="330" height="48" rx="12"/><text class="dg-t" x="565" y="212" text-anchor="middle">on fail</text><text class="dg-s" x="565" y="230" text-anchor="middle">retry · escalate · notify · ask · abort</text>
''' % {"m": m}
    return svg("0 0 740 250", "A task is handed to an agent; the engine runs the ensure checks; if they hold the task is done, if not the agent is told what was measured and tries again, and when tries are spent on fail plays", b, m)

def signals():
    m = "ah2"
    b = '''
<rect class="dg-box" x="10" y="30" width="170" height="80" rx="12"/><text class="dg-t" x="95" y="62" text-anchor="middle">watch</text><text class="dg-s" x="95" y="82" text-anchor="middle">schedule every 1h</text><text class="dg-s" x="95" y="98" text-anchor="middle">as owner</text>
<path class="dg-coral" d="M180 55 C230 55 230 48 270 48" marker-end="url(#%(m)s)"/><path class="dg-coral" d="M180 85 C230 85 230 108 270 108" marker-end="url(#%(m)s)"/>
<rect class="dg-hot" x="274" y="30" width="170" height="36" rx="18"/><text class="dg-m" x="359" y="53" text-anchor="middle">signup_spike</text>
<rect class="dg-hot" x="274" y="90" width="170" height="36" rx="18"/><text class="dg-m" x="359" y="113" text-anchor="middle">incident</text>
<text class="dg-c" x="226" y="30" text-anchor="middle">emit</text>
<path class="dg-coral" d="M444 48 H516" marker-end="url(#%(m)s)"/><path class="dg-coral" d="M444 108 H516" marker-end="url(#%(m)s)"/>
<text class="dg-c" x="480" y="40" text-anchor="middle">on signal</text>
<rect class="dg-box" x="520" y="22" width="210" height="54" rx="12"/><text class="dg-t" x="625" y="46" text-anchor="middle">celebrate</text><text class="dg-s" x="625" y="64" text-anchor="middle">as marketing</text>
<rect class="dg-box" x="520" y="82" width="210" height="54" rx="12"/><text class="dg-t" x="625" y="106" text-anchor="middle">report_incident</text><text class="dg-s" x="625" y="124" text-anchor="middle">as owner</text>
<rect class="dg-box" x="10" y="200" width="720" height="52" rx="12"/><text class="dg-t" x="26" y="222">team board</text><text class="dg-m" x="26" y="241">signups_this_week · posts_published · open_incidents</text>
<path class="dg-dash" d="M95 110 V196" marker-end="url(#%(m)s)"/><text class="dg-c" x="104" y="160">post signups_this_week += n</text>
<path class="dg-dash" d="M650 136 V196" marker-end="url(#%(m)s)"/><text class="dg-c" x="640" y="168" text-anchor="end">post posts_published += 1</text>
''' % {"m": m}
    return svg("0 0 740 262", "The watch workflow emits two signals; the workflows that listen begin runs of their own; all of them post to and read the same figures on the team board", b, m)

def parked():
    m = "ah3"
    b = '''
<text class="dg-s" x="10" y="26">process</text>
<rect class="dg-done" x="10" y="36" width="190" height="40" rx="10"/><text class="dg-m" x="105" y="61" text-anchor="middle">plays 1.1, 1.2</text>
<rect class="dg-park" x="210" y="36" width="300" height="40" rx="10"/><text class="dg-m" x="360" y="61" text-anchor="middle">nothing running · no model</text>
<rect class="dg-done" x="520" y="36" width="210" height="40" rx="10"/><text class="dg-m" x="625" y="61" text-anchor="middle">reads journal, plays 1.3</text>
<text class="dg-s" x="10" y="110">journal</text>
<g class="dg-m">
<rect class="dg-box" x="10" y="120" width="92" height="34" rx="8"/><text x="56" y="142" text-anchor="middle">task.done</text>
<rect class="dg-box" x="108" y="120" width="130" height="34" rx="8"/><text x="173" y="142" text-anchor="middle">signal.waiting</text>
<rect class="dg-hot" x="470" y="120" width="140" height="34" rx="8"/><text x="540" y="142" text-anchor="middle">signal.received</text>
<rect class="dg-box" x="616" y="120" width="114" height="34" rx="8"/><text x="673" y="142" text-anchor="middle">task.done</text>
</g>
<path class="dg-dash" d="M173 154 V190 H540 V158" marker-end="url(#%(m)s)"/>
<text class="dg-c" x="356" y="184" text-anchor="middle">emit, leash emit or POST /signals · or 30 s look of leash serve</text>
<text class="dg-s" x="356" y="214" text-anchor="middle">a timeout is a moment on the journal: reply is none when it passes</text>
''' % {"m": m}
    return svg("0 0 740 226", "A run plays its first steps, parks on its journal while it waits for a signal with no process and no model, then wakes when the signal arrives and goes on at the next step", b, m)

def versions():
    m = "ah4"
    b = '''
<text class="dg-s" x="10" y="22">time</text><path class="dg-line" d="M50 18 H730" marker-end="url(#%(m)s)"/>
<rect class="dg-box" x="10" y="40" width="720" height="40" rx="10"/><text class="dg-m" x="24" y="65">run A · begins on version 1 · wait 30d</text>
<rect class="dg-park" x="330" y="46" width="390" height="28" rx="8"/><text class="dg-m" x="525" y="65" text-anchor="middle">parked on its journal</text>
<rect class="dg-hot" x="10" y="100" width="340" height="40" rx="10"/><text class="dg-m" x="24" y="125">version 1 kept beside the journal</text>
<rect class="dg-hot" x="370" y="100" width="360" height="40" rx="10"/><text class="dg-m" x="384" y="125">program edited: newest is version 2</text>
<rect class="dg-box" x="370" y="160" width="360" height="40" rx="10"/><text class="dg-m" x="384" y="185">run B · begins on version 2</text>
<path class="dg-dash" d="M720 80 C735 100 735 100 720 120" />
<text class="dg-c" x="10" y="226">run A wakes and finishes on version 1, hooks and audit included</text>
''' % {"m": m}
    return svg("0 0 740 238", "Run A begins on version 1 and parks; the program is edited to version 2; run B begins on version 2; run A wakes later and still finishes on version 1", b, m)
