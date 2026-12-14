(function () {
  'use strict';
  var root = document.documentElement;
  var reduce = window.matchMedia('(prefers-reduced-motion: reduce)');

  /* ---------- theme ---------- */
  var tbtn = document.getElementById('theme');
  function effective() {
    var t = root.getAttribute('data-theme');
    if (t) return t;
    return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  }
  if (tbtn) tbtn.addEventListener('click', function () {
    var next = effective() === 'dark' ? 'light' : 'dark';
    root.setAttribute('data-theme', next);
    try { localStorage.setItem('leash-theme', next); } catch (e) {}
    tbtn.setAttribute('aria-label', 'Switch to ' + (next === 'dark' ? 'light' : 'dark') + ' theme');
  });
  if (tbtn) tbtn.setAttribute('aria-label', 'Switch to ' + (effective() === 'dark' ? 'light' : 'dark') + ' theme');

  /* ---------- copy ---------- */
  function copyText(text, btn) {
    function ok() {
      var lab = btn.querySelector('.t');
      var old = lab.textContent;
      lab.textContent = 'Copied';
      btn.classList.add('done');
      setTimeout(function () { lab.textContent = old; btn.classList.remove('done'); }, 1600);
    }
    if (navigator.clipboard && window.isSecureContext) {
      navigator.clipboard.writeText(text).then(ok, fallback);
    } else fallback();
    function fallback() {
      var ta = document.createElement('textarea');
      ta.value = text; ta.setAttribute('readonly', ''); ta.style.position = 'fixed'; ta.style.opacity = '0';
      document.body.appendChild(ta); ta.select();
      try { document.execCommand('copy'); ok(); } catch (e) {}
      document.body.removeChild(ta);
    }
  }
  function mdOf(id) {
    var el = document.getElementById('md-' + id);
    return el ? el.textContent.replace(/<\\\//g, '</') : '';
  }
  document.addEventListener('click', function (e) {
    var m = e.target.closest('[data-copy-md]');
    if (m) {
      var id = m.getAttribute('data-copy-md'), text;
      if (id === 'all') {
        text = Array.prototype.map.call(document.querySelectorAll('script[type="text/markdown"]'), function (el) { return mdOf(el.id.slice(3)).trim(); }).join('\n\n');
        text = '# Leash: the field guide\n\n' + text + '\n';
      } else text = mdOf(id);
      copyText(text, m);
      return;
    }
    var b = e.target.closest('[data-copy]');
    if (!b) return;
    var src = b.getAttribute('data-copy');
    var text;
    if (src === 'prev') text = b.closest('.code').querySelector('pre').textContent.replace(/\n$/, '');
    else text = document.getElementById(src).textContent.trim();
    copyText(text, b);
  });

  /* ---------- chapter navigation ---------- */
  var chapters = Array.prototype.slice.call(document.querySelectorAll('.chapter'));
  var navLinks = Array.prototype.slice.call(document.querySelectorAll('.chapnav a[data-ch]'));
  var curLabel = document.getElementById('chapcur');
  var chapBtn = document.getElementById('chapbtn');
  var chapNav = document.getElementById('chapnav');
  if (chapBtn) chapBtn.addEventListener('click', function () {
    var open = chapNav.classList.toggle('open');
    chapBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
  });
  if (chapNav) chapNav.addEventListener('click', function (e) {
    if (e.target.closest('a') && window.matchMedia('(max-width: 959px)').matches) {
      chapNav.classList.remove('open'); chapBtn.setAttribute('aria-expanded', 'false');
    }
  });
  var heads = [];
  chapters.forEach(function (c) {
    heads.push({ el: c, ch: c.id, id: c.id });
    Array.prototype.forEach.call(c.querySelectorAll('h3[id]'), function (h) { heads.push({ el: h, ch: c.id, id: h.id }); });
  });
  var ticking = false, lastCh = null, lastId = null;
  function spy() {
    ticking = false;
    var limit = window.matchMedia('(min-width: 960px)').matches ? 110 : 150;
    var guide = document.querySelector('.guide');
    if (!guide) return;
    var gr = guide.getBoundingClientRect();
    if (gr.top > limit + 40 || gr.bottom < limit) { setActive(null, null); return; }
    var cur = heads[0];
    for (var i = 0; i < heads.length; i++) {
      if (heads[i].el.getBoundingClientRect().top <= limit) cur = heads[i]; else break;
    }
    setActive(cur.ch, cur.id);
  }
  function setActive(ch, id) {
    if (ch === lastCh && id === lastId) return;
    lastCh = ch; lastId = id;
    navLinks.forEach(function (a) {
      var on = a.getAttribute('data-ch') === ch;
      var li = a.parentNode;
      if (on) { a.setAttribute('aria-current', 'true'); li.classList.add('active'); }
      else { a.removeAttribute('aria-current'); li.classList.remove('active'); }
    });
    Array.prototype.forEach.call(document.querySelectorAll('.onpage a'), function (a) {
      if (a.getAttribute('href') === '#' + id && id !== ch) a.setAttribute('aria-current', 'true'); else a.removeAttribute('aria-current');
    });
    if (curLabel) {
      var a = ch && document.querySelector('.chapnav a[data-ch="' + ch + '"]');
      curLabel.textContent = a ? a.getAttribute('data-label') : 'Field guide';
    }
  }
  window.addEventListener('scroll', function () { if (!ticking) { ticking = true; requestAnimationFrame(spy); } }, { passive: true });
  window.addEventListener('resize', spy);
  spy();

  /* ---------- search ---------- */
  var input = document.getElementById('q');
  var box = document.getElementById('results');
  var index = [];
  function buildIndex() {
    chapters.forEach(function (c) {
      var chTitle = c.querySelector('h2').getAttribute('data-title');
      var no = c.getAttribute('data-no');
      var curHead = { id: c.id, text: chTitle };
      index.push({ ch: chTitle, no: no, id: c.id, head: chTitle, text: '', isHead: true });
      var nodes = c.querySelectorAll('h3, p, li, dd, .v, .k, pre, figcaption');
      Array.prototype.forEach.call(nodes, function (n) {
        if (n.tagName === 'H3') {
          curHead = { id: n.id || c.id, text: n.textContent.trim() };
          index.push({ ch: chTitle, no: no, id: curHead.id, head: curHead.text, text: '', isHead: true });
          return;
        }
        if (n.tagName === 'LI' && n.querySelector('p')) return;
        var t = n.textContent.replace(/\s+/g, ' ').trim();
        if (t.length < 3) return;
        index.push({ ch: chTitle, no: no, id: curHead.id, head: curHead.text, text: t, isHead: false, code: n.tagName === 'PRE' });
      });
    });
    index.forEach(function (e) { e.hl = e.head.toLowerCase(); e.tl = e.text.toLowerCase(); e.cl = (e.ch + ' ' + e.head).toLowerCase(); });
  }
  function esc(s) { return s.replace(/[&<>"]/g, function (c) { return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]; }); }
  function mark(s, toks) {
    var out = esc(s);
    toks.forEach(function (t) {
      var re = new RegExp('(' + esc(t).replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + ')', 'ig');
      out = out.replace(re, '<mark>$1</mark>');
    });
    return out;
  }
  function snippet(e, toks) {
    var t = e.text, low = e.tl, pos = -1;
    for (var i = 0; i < toks.length; i++) { var p = low.indexOf(toks[i]); if (p >= 0 && (pos < 0 || p < pos)) pos = p; }
    if (pos < 0) pos = 0;
    var start = Math.max(0, pos - 40), end = Math.min(t.length, start + 130);
    return (start > 0 ? '… ' : '') + t.slice(start, end) + (end < t.length ? ' …' : '');
  }
  var sel = -1, shown = [];
  function run(q) {
    q = q.trim().toLowerCase();
    if (q.length < 2) { box.classList.remove('open'); box.innerHTML = ''; input.setAttribute('aria-expanded', 'false'); return; }
    if (!index.length) buildIndex();
    var toks = q.split(/\s+/).filter(Boolean);
    var scored = [];
    index.forEach(function (e) {
      var hay = e.cl + ' ' + e.tl, ok = true, score = 0;
      for (var i = 0; i < toks.length; i++) {
        if (hay.indexOf(toks[i]) < 0) { ok = false; break; }
        if (e.hl.indexOf(toks[i]) >= 0) score += 6;
        if (e.cl.indexOf(toks[i]) >= 0) score += 2;
        if (e.isHead) score += 3;
        if (e.hl === q) score += 8;
        if (e.code) score -= 1;
      }
      if (ok) scored.push({ e: e, s: score });
    });
    scored.sort(function (a, b) { return b.s - a.s; });
    var seen = {}, out = [];
    scored.forEach(function (x) {
      var k = x.e.id + '|' + (x.e.isHead ? 'h' : x.e.text.slice(0, 40));
      var hk = x.e.id + '|h';
      if (x.e.isHead) { if (seen[hk]) return; seen[hk] = 1; }
      else if (seen[k]) return; else seen[k] = 1;
      if (out.length < 12) out.push(x.e);
    });
    shown = out; sel = -1;
    if (!out.length) box.innerHTML = '<div class="none">No match for “' + esc(q) + '”.</div>';
    else box.innerHTML = out.map(function (e, i) {
      return '<a href="#' + esc(e.id) + '" role="option" id="res' + i + '" aria-selected="false"><span class="r-where">' + esc(e.no + ' · ' + e.ch) + '</span><span class="r-head">' + mark(e.head, toks) + '</span>' +
        (e.isHead ? '' : '<span class="r-text">' + mark(snippet(e, toks), toks) + '</span>') + '</a>';
    }).join('');
    box.classList.add('open'); input.setAttribute('aria-expanded', 'true');
  }
  function choose(i) {
    var links = box.querySelectorAll('a');
    Array.prototype.forEach.call(links, function (a, j) { a.setAttribute('aria-selected', j === i ? 'true' : 'false'); });
    sel = i;
    if (links[i]) { links[i].scrollIntoView({ block: 'nearest' }); input.setAttribute('aria-activedescendant', 'res' + i); }
  }
  function closeBox() { box.classList.remove('open'); input.setAttribute('aria-expanded', 'false'); }
  if (input) {
    input.addEventListener('input', function () { run(input.value); });
    input.addEventListener('focus', function () { if (input.value.trim().length > 1) run(input.value); });
    input.addEventListener('keydown', function (e) {
      var n = box.querySelectorAll('a').length;
      if (e.key === 'ArrowDown') { e.preventDefault(); if (n) choose((sel + 1) % n); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); if (n) choose((sel - 1 + n) % n); }
      else if (e.key === 'Enter') { var a = box.querySelectorAll('a')[sel < 0 ? 0 : sel]; if (a) { e.preventDefault(); a.click(); } }
      else if (e.key === 'Escape') { closeBox(); input.blur(); }
    });
    box.addEventListener('click', function (e) {
      var a = e.target.closest('a'); if (!a) return;
      closeBox(); input.blur();
      var id = a.getAttribute('href').slice(1);
      setTimeout(function () { var t = document.getElementById(id); if (t) { t.classList.remove('flash'); void t.offsetWidth; t.classList.add('flash'); } }, 50);
    });
    document.addEventListener('click', function (e) { if (!e.target.closest('.search')) closeBox(); });
    document.addEventListener('keydown', function (e) {
      if (e.key === '/' && !/^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement.tagName)) { e.preventDefault(); input.focus(); input.select(); }
    });
  }

  /* ---------- hero: walkers on the leash ---------- */
  var rope = document.getElementById('rope');
  var wA = document.getElementById('walkA'), wB = document.getElementById('walkB');
  if (rope && wA && wB) {
    var L = rope.getTotalLength();
    function lenAt(x, y) {
      var best = 0, bd = 1e9;
      for (var s = 0; s <= L; s += 2) { var p = rope.getPointAtLength(s); var d = (p.x - x) * (p.x - x) + (p.y - y) * (p.y - y); if (d < bd) { bd = d; best = s; } }
      return best;
    }
    var st = {};
    Array.prototype.forEach.call(document.querySelectorAll('.st-a'), function (g) {
      st[g.getAttribute('data-k')] = lenAt(+g.getAttribute('data-x'), +g.getAttribute('data-y'));
    });
    function put(el, s, dy) { var p = rope.getPointAtLength(Math.max(0, Math.min(L, s))); el.setAttribute('transform', 'translate(' + p.x.toFixed(1) + ' ' + (p.y + (dy || 0)).toFixed(1) + ')'); }
    var gateB = st.ensure - 46;
    put(wB, gateB, 0);
    var stops = [st.agent, st.task, st.ensure, st.ask, st.audit];
    var says = ['model ready', 'working on it', '\u2713 4 checks pass', 'owner said yes', '\u2713 plan played'];
    var chip = wA.querySelector('.d-chip'), chipT = document.getElementById('chipA'), chipBg = document.getElementById('chipA-bg');
    function say(i) {
      if (!chip) return;
      if (i < 0) { chip.classList.remove('on'); return; }
      chipT.textContent = says[i];
      var w = (chipT.getComputedTextLength ? chipT.getComputedTextLength() : says[i].length * 8) + 24;
      chipBg.setAttribute('x', (-w / 2).toFixed(1)); chipBg.setAttribute('width', w.toFixed(1));
      chip.classList.add('on');
    }
    var pos = Math.max(0, st.agent - 160);
    function staticPose() { put(wA, st.ask, 0); put(wB, gateB, 0); wA.classList.remove('moving'); say(3); }
    var raf = null, last = 0, pause = 0, visible = true;
    function frame(ts) {
      raf = requestAnimationFrame(frame);
      if (!last) last = ts;
      var dt = Math.min(0.05, (ts - last) / 1000); last = ts;
      if (pause > 0) { pause -= dt; if (pause <= 0) { say(-1); wA.classList.add('moving'); } }
      else {
        var before = pos; pos += 62 * dt;
        wA.classList.add('moving');
        for (var i = 0; i < stops.length; i++) if (before < stops[i] && pos >= stops[i]) { pause = 1.6; pos = stops[i]; say(i); wA.classList.remove('moving'); break; }
        if (pos >= L) { pos = Math.max(0, st.agent - 160); wA.style.opacity = 0; }
        else wA.style.opacity = Math.min(1, (pos - Math.max(0, st.agent - 160)) / 40 + 0.0);
      }
      put(wA, pos, 0);
      put(wB, gateB + Math.sin(ts / 700) * 5, 0);
    }
    function start() { if (!raf && !reduce.matches && visible) { last = 0; raf = requestAnimationFrame(frame); } }
    function stop() { if (raf) { cancelAnimationFrame(raf); raf = null; } }
    function sync() { if (reduce.matches) { stop(); staticPose(); } else start(); }
    if (reduce.addEventListener) reduce.addEventListener('change', sync);
    if ('IntersectionObserver' in window) new IntersectionObserver(function (en) { visible = en[0].isIntersecting; if (visible) sync(); else stop(); }).observe(rope.ownerSVGElement);
    sync();
  }
})();
