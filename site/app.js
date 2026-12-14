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
      var old = lab.getAttribute('data-label') || lab.textContent;
      lab.setAttribute('data-label', old);
      lab.textContent = 'Copied';
      btn.classList.add('done');
      setTimeout(function () { lab.textContent = old; btn.classList.remove('done'); }, 1600);
    }
    function fallback() {
      var ta = document.createElement('textarea');
      ta.value = text; ta.setAttribute('readonly', ''); ta.style.position = 'fixed'; ta.style.top = '0'; ta.style.opacity = '0';
      document.body.appendChild(ta); ta.select();
      try { document.execCommand('copy'); ok(); } catch (e) {}
      document.body.removeChild(ta);
    }
    if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(ok, fallback);
    else fallback();
  }
  document.addEventListener('click', function (e) {
    var m = e.target.closest('[data-copy-md]');
    if (m) {
      var el = document.getElementById('md-' + m.getAttribute('data-copy-md'));
      if (el) copyText(el.textContent.replace(/<\\\//g, '</').trim() + '\n', m);
      return;
    }
    var b = e.target.closest('[data-copy]');
    if (!b) return;
    var src = b.getAttribute('data-copy'), text;
    if (src === 'prev') text = b.closest('.code').querySelector('pre').textContent.replace(/\n$/, '');
    else text = document.getElementById(src).textContent.trim();
    copyText(text, b);
  });

  /* ---------- the book: sidebar ---------- */
  var body = document.body;
  var menu = document.getElementById('menu');
  var sidebar = document.getElementById('sidebar');
  var backdrop = document.getElementById('sb-backdrop');
  var narrow = window.matchMedia('(max-width: 999px)');
  function setMenu(open) {
    if (!menu) return;
    body.classList.toggle('sb-open', open);
    menu.setAttribute('aria-expanded', open ? 'true' : 'false');
    if (backdrop) backdrop.hidden = !open;
    if (open) {
      var cur = sidebar.querySelector('[aria-current="page"]') || sidebar.querySelector('a');
      if (cur) cur.focus({ preventScroll: true });
    }
  }
  if (menu) menu.addEventListener('click', function () { setMenu(!body.classList.contains('sb-open')); });
  if (backdrop) backdrop.addEventListener('click', function () { setMenu(false); menu.focus(); });
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && body.classList.contains('sb-open')) { setMenu(false); menu.focus(); }
  });
  if (narrow.addEventListener) narrow.addEventListener('change', function () { if (!narrow.matches) setMenu(false); });
  if (sidebar) {
    sidebar.addEventListener('click', function (e) {
      var f = e.target.closest('.sb-fold');
      if (!f) return;
      var li = f.closest('.sb-ch');
      var open = li.classList.toggle('open');
      f.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
    var cur = sidebar.querySelector('[aria-current="page"]');
    if (cur) {
      var inner = sidebar.querySelector('.sb-inner');
      var r = cur.getBoundingClientRect(), ir = inner.getBoundingClientRect();
      if (r.bottom > ir.bottom - 40 || r.top < ir.top) inner.scrollTop += r.top - ir.top - ir.height / 3;
    }
  }

  /* ---------- the book: on this page ---------- */
  var otp = Array.prototype.slice.call(document.querySelectorAll('.otp a'));
  var heads = otp.map(function (a) { return document.getElementById(decodeURIComponent(a.getAttribute('href').slice(1))); });
  var ticking = false, lastOn = -2;
  function spy() {
    ticking = false;
    var on = -1;
    for (var i = 0; i < heads.length; i++) {
      if (heads[i] && heads[i].getBoundingClientRect().top <= 110) on = i; else break;
    }
    // at the very bottom, the last heading in view is the one being read
    if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 4) {
      for (var j = heads.length - 1; j > on; j--) if (heads[j] && heads[j].getBoundingClientRect().top < window.innerHeight) { on = j; break; }
    }
    if (on === lastOn) return;
    lastOn = on;
    otp.forEach(function (a, i) { if (i === on) a.setAttribute('aria-current', 'true'); else a.removeAttribute('aria-current'); });
  }
  if (otp.length) {
    window.addEventListener('scroll', function () { if (!ticking) { ticking = true; requestAnimationFrame(spy); } }, { passive: true });
    spy();
  }
  document.addEventListener('click', function (e) {
    var a = e.target.closest('.otp-inline a');
    if (a) a.closest('details').open = false;
  });

  /* ---------- the book: previous and next with the arrow keys ---------- */
  document.addEventListener('keydown', function (e) {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement.tagName)) return;
    var rel = e.key === 'ArrowLeft' ? 'prev' : e.key === 'ArrowRight' ? 'next' : null;
    if (!rel) return;
    var a = document.querySelector('.pager a[rel="' + rel + '"]');
    if (a) { e.preventDefault(); location.href = a.href; }
  });

  /* ---------- search: an index of every page, built with the site ---------- */
  var rootPath = root.getAttribute('data-root') || '';
  var input = document.getElementById('q');
  var box = document.getElementById('results');
  var index = null, loading = false, pending = null;
  function load(then) {
    if (index) { then(); return; }
    pending = then;
    if (loading) return;
    loading = true;
    var s = document.createElement('script');
    s.src = rootPath + 'search-index.js';
    s.onload = function () {
      index = (window.LEASH_INDEX || []).map(function (e) {
        e.hl = e.h.toLowerCase(); e.pl = e.p.toLowerCase(); e.tl = e.x.toLowerCase(); return e;
      });
      if (pending) pending();
    };
    s.onerror = function () { loading = false; };
    document.head.appendChild(s);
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
    var t = e.x, low = e.tl, pos = -1;
    for (var i = 0; i < toks.length; i++) { var p = low.indexOf(toks[i]); if (p >= 0 && (pos < 0 || p < pos)) pos = p; }
    if (pos < 0) pos = 0;
    var start = Math.max(0, pos - 50), end = Math.min(t.length, start + 150);
    return (start > 0 ? '… ' : '') + t.slice(start, end) + (end < t.length ? ' …' : '');
  }
  var sel = -1;
  function run(q) {
    q = q.trim().toLowerCase();
    if (q.length < 2) { closeBox(); box.innerHTML = ''; return; }
    load(function () { show(q); });
  }
  function show(q) {
    if (input.value.trim().toLowerCase() !== q) return;
    var toks = q.split(/\s+/).filter(Boolean);
    var scored = [];
    index.forEach(function (e) {
      var score = 0;
      for (var i = 0; i < toks.length; i++) {
        var t = toks[i], inH = e.hl.indexOf(t) >= 0, inP = e.pl.indexOf(t) >= 0, inX = e.tl.indexOf(t) >= 0;
        if (!inH && !inP && !inX) return;
        if (inH) score += 8;
        if (inP) score += 4;
        if (inX) score += 1 + Math.min(3, e.tl.split(t).length - 1) * 0.5;
      }
      if (e.hl === q) score += 10;
      if (!e.a) score += 1;
      scored.push({ e: e, s: score });
    });
    scored.sort(function (a, b) { return b.s - a.s; });
    var out = scored.slice(0, 14).map(function (x) { return x.e; });
    sel = -1;
    if (!out.length) box.innerHTML = '<div class="none">No match for “' + esc(q) + '”.</div>';
    else box.innerHTML = out.map(function (e, i) {
      var href = rootPath + e.u + (e.a ? '#' + e.a : '');
      var where = e.c + (e.a ? ' · ' + e.p : '');
      return '<a href="' + esc(href) + '" role="option" id="res' + i + '" aria-selected="false"><span class="r-where">' + esc(where) + '</span><span class="r-head">' + mark(e.h, toks) + '</span>' +
        (e.x ? '<span class="r-text">' + mark(snippet(e, toks), toks) + '</span>' : '') + '</a>';
    }).join('');
    box.classList.add('open'); input.setAttribute('aria-expanded', 'true');
  }
  function choose(i) {
    var links = box.querySelectorAll('a');
    Array.prototype.forEach.call(links, function (a, j) { a.setAttribute('aria-selected', j === i ? 'true' : 'false'); });
    sel = i;
    if (links[i]) { links[i].scrollIntoView({ block: 'nearest' }); input.setAttribute('aria-activedescendant', 'res' + i); }
  }
  function closeBox() { if (!box) return; box.classList.remove('open'); input.setAttribute('aria-expanded', 'false'); input.removeAttribute('aria-activedescendant'); }
  if (input) {
    input.addEventListener('input', function () { run(input.value); });
    input.addEventListener('focus', function () { load(function () {}); if (input.value.trim().length > 1) run(input.value); });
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
      var u = new URL(a.href, location.href);
      if (u.pathname === location.pathname && u.hash) {
        setTimeout(function () { var t = document.getElementById(decodeURIComponent(u.hash.slice(1))); if (t) { t.classList.remove('flash'); void t.offsetWidth; t.classList.add('flash'); } }, 50);
      }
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
