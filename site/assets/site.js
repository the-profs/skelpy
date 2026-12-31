/* The site of Skelpy. No libraries. Without this file every page is complete and still.
   One blue line runs through the anchors a page places (data-wire), drawn as the page scrolls, and carries one value
   that every page of the site shares (data-stock, data-buy).
   Parts, in order: the shared value, the line, the scenes the page holds still, the scroll loop, the instruments. */
(function () {
  'use strict';

  var d = document, w = window, root = d.documentElement;
  var $ = function (s, c) { return (c || d).querySelector(s); };
  var $$ = function (s, c) { return Array.prototype.slice.call((c || d).querySelectorAll(s)); };
  var motion = root.classList.contains('wired');   // set in the head; never under reduced motion
  var EASE = 'cubic-bezier(.16,1,.3,1)';
  var NS = 'http://www.w3.org/2000/svg';
  var GUTTER = 14;     // x of the wire on a narrow screen
  var HEAD = 0.66;     // how far down the window the head of the wire runs
  var CORNER = 20;     // radius of a turn

  function narrow() { return w.innerWidth <= 1000; }
  function clamp(v, a, b) { return v < a ? a : v > b ? b : v; }
  function smooth(t) { t = clamp(t, 0, 1); return t * t * (3 - 2 * t); }
  function r1(v) { return Math.round(v * 10) / 10; }
  function el(tag, cls, text) { var e = d.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }
  function svg(tag, attrs) { var e = d.createElementNS(NS, tag); for (var k in attrs) e.setAttribute(k, attrs[k]); return e; }
  /* Where an element is on the page. Read from the layout, so a transform does not move it. */
  function place(node) {
    var x = 0, y = 0, n = node;
    while (n) {
      x += n.offsetLeft + (n !== node ? n.clientLeft : 0);
      y += n.offsetTop + (n !== node ? n.clientTop : 0);
      n = n.offsetParent;
    }
    return { x: x, y: y };
  }

  /* ---------- 1. The shared value ---------- */

  var START = 5, SAVE = 'skelpy-value';
  var state = { stock: START, events: 1, log: [START] };   // log: the value after each event this tab has seen
  function keep() { try { w.sessionStorage.setItem(SAVE, JSON.stringify(state)); } catch (e) {} }
  function recall() {
    try {
      var v = JSON.parse(w.sessionStorage.getItem(SAVE));
      if (!v || typeof v.stock !== 'number') return;
      state.stock = clamp(Math.round(v.stock), 0, START); state.events = Math.max(1, v.events | 0); state.told = v.told | 0;
      if (Array.isArray(v.log) && v.log.length) state.log = v.log.slice(-48).map(Number);
    } catch (e) {}
  }
  var heroLog = $('#hero-log'), toastEl = $('#toast'), toastT = 0;

  function flip(node, to) {
    var cur = node.lastElementChild;
    if (cur && cur.textContent === String(to)) return;
    var nu = el('span', 'num__v', to);
    $$('.num__v', node).forEach(function (o) { if (o !== cur) o.remove(); });
    if (!cur) node.textContent = '';   // first time: the number written in the page
    node.appendChild(nu);
    if (!cur) return;
    if (!motion || !cur.animate) { cur.remove(); return; }
    var dir = Number(to) < Number(cur.textContent) ? 1 : -1;   // a falling number leaves downwards
    cur.animate([{ transform: 'translateY(0)' }, { transform: 'translateY(' + dir * 105 + '%)' }],
      { duration: 380, easing: EASE, fill: 'forwards' }).onfinish = function () { cur.remove(); };
    nu.animate([{ transform: 'translateY(' + -dir * 105 + '%)' }, { transform: 'translateY(0)' }],
      { duration: 380, easing: EASE });
  }

  function paint() {
    var out = state.stock <= 0;
    $$('[data-stock]').forEach(function (n) { flip(n, state.stock); });
    $$('[data-buy]').forEach(function (b) {
      if (!b.dataset.label) b.dataset.label = b.textContent;
      // not the disabled attribute: a button somebody is on keeps the focus when the stock runs out
      b.setAttribute('aria-disabled', out ? 'true' : 'false');
      b.textContent = out ? 'sold out' : b.dataset.label;
    });
    $$('[data-reset]').forEach(function (b) { if (!b.classList.contains('again--always')) b.hidden = !out; });
    // the pill follows to every page, so at zero it is the way back: its one button changes place with the other
    var held = d.activeElement && d.activeElement.closest('#pill');
    if (held && held.querySelector(out ? '[data-reset]' : '[data-buy]') !== d.activeElement) held.querySelector(out ? '[data-reset]' : '[data-buy]').focus();
    $$('[data-events]').forEach(function (n) { n.textContent = state.events; });
    $$('[data-events-word]').forEach(function (n) { n.textContent = state.events === 1 ? 'event' : 'events'; });
    // the log of this visit, a bead for each event
    $$('[data-beads]').forEach(function (box) {
      box.textContent = '';
      state.log.forEach(function (v, i) {
        var b = el('button', 'ownbead', v); b.type = 'button';
        b.setAttribute('data-own', i); b.setAttribute('aria-label', 'Event ' + (i + 1) + ': stock was ' + v);
        if (i === state.log.length - 1) b.setAttribute('aria-pressed', 'true');
        box.appendChild(b);
      });
    });
    $$('[data-own-out]').forEach(function (n) { n.textContent = 'Now, after ' + state.log.length + (state.log.length === 1 ? ' event' : ' events') + ': stock = ' + state.stock + '.'; });
  }
  function ownAt(b) {
    var i = Number(b.dataset.own), v = state.log[i], last = i === state.log.length - 1;
    $$('.ownbead').forEach(function (o) { o.setAttribute('aria-pressed', o === b ? 'true' : 'false'); });
    $$('[data-own-out]').forEach(function (n) {
      n.textContent = last ? 'Now, after ' + state.log.length + (state.log.length === 1 ? ' event' : ' events') + ': stock = ' + v + '.'
        : 'Read up to event ' + (i + 1) + ' of ' + state.log.length + ': stock was ' + v + '.';
    });
  }
  function note() { state.log.push(state.stock); if (state.log.length > 48) state.log.shift(); }

  function say(html) { if (heroLog) heroLog.innerHTML = html; }
  function toast(text) {
    if (!toastEl) return;
    toastEl.textContent = text; toastEl.hidden = false;
    clearTimeout(toastT); toastT = setTimeout(function () { toastEl.hidden = true; }, 6000);
  }

  /* One call, traced, in the back end scene. */
  function trace(from) {
    var set = function (k, t) { var n = $('[data-tr="' + k + '"]'); if (n) n.textContent = t; };
    set('call', 'buy() from ' + from);
    set('commit', 'stock ' + (state.stock + 1) + ' to ' + state.stock);
    set('event', 'number ' + state.events + ', durable before the answer');
    if (!motion) return;
    $$('#trace li').forEach(function (li, i) {
      setTimeout(function () { li.classList.remove('is-run'); void li.offsetWidth; li.classList.add('is-run'); }, i * 120);
    });
  }

  function buy(from, btn) {
    if (state.stock <= 0) return;
    state.stock -= 1; state.events += 1; note();
    var stage = $('.hero__stage'); if (stage) stage.classList.add('is-bought');
    say(state.stock > 0
      ? '<b>buy()</b> from ' + from + '. Every window shows <b>' + state.stock + '</b>, and nobody refreshed.'
      : '<b>Sold out.</b> Every window knew in the same instant.');
    paint(); trace(from); pulse(); blink(); send('state');
  }
  function reset() {
    state.stock = START; state.events += 1; note();
    say('Back to <b>' + START + '</b>. That was one event too.');
    paint(); pulse(); send('state');
  }
  function blink() {
    var led = $('.led'); if (!led || !motion) return;
    led.classList.remove('is-blink'); void led.offsetWidth; led.classList.add('is-blink');
  }

  /* The same value in every window of this browser. */
  var chan = null, KEY = 'skelpy-site', me = Math.random().toString(36).slice(2);
  function send(type) {
    keep();
    var msg = { t: type, stock: state.stock, events: state.events, id: me, n: Date.now() };
    try { if (chan) { chan.postMessage(msg); return; } } catch (e) {}
    try { w.localStorage.setItem(KEY, JSON.stringify(msg)); } catch (e) {}
  }
  function adopt(msg, loud) {
    if (typeof msg.stock !== 'number') return;
    var was = state.stock;
    state.stock = clamp(Math.round(msg.stock), 0, START);
    state.events = Math.max(state.events, msg.events | 0, 1);
    if (state.stock !== was) note();
    keep();
    paint();
    if (loud && state.stock !== was) {
      say(state.stock < was
        ? 'Another window bought one. This one shows <b>' + state.stock + '</b>, and you did nothing.'
        : 'Another window started again. Back to <b>' + state.stock + '</b>.');
      pulse(); blink();
    }
  }
  function hear(msg) {
    if (!msg || msg.id === me) return;
    if (msg.t === 'hello') { send('welcome'); toast('A second window joined. Buy in either.'); }
    else if (msg.t === 'welcome') { adopt(msg, false); toast('A second window joined. Buy in either.'); }
    else if (msg.t === 'state') adopt(msg, true);
  }
  function listen() {
    try {
      if ('BroadcastChannel' in w) { chan = new BroadcastChannel(KEY); chan.onmessage = function (e) { hear(e.data); }; }
    } catch (e) { chan = null; }
    if (!chan) {
      try {
        w.addEventListener('storage', function (e) {
          if (e.key !== KEY || !e.newValue) return;
          try { hear(JSON.parse(e.newValue)); } catch (x) {}
        });
      } catch (e) {}
    }
    send('hello');
  }

  /* ---------- 2. The wire ---------- */

  var W = {
    svg: null, gMain: null, gSeal: null, gBr: null, gPulse: null,
    segs: [],          // pieces of the main line, in order: { el, d, len, start, v }
    ys: [], ls: [],    // the height of the line against its length, sampled
    total: 0,
    gapAt: -1,         // the length at which the line stops for the knot
    branches: [],      // { g, d, len, rev, lit }
    bead: null,
    built: false
  };

  function readAnchors(sel) {
    var nar = narrow();
    return $$(sel).filter(function (a) {
      var only = a.dataset.only;
      if ((only === 'd' && nar) || (only === 'm' && !nar)) return false;
      return a.offsetParent !== null;
    }).map(function (a) {
      var p = place(a);
      if (a.hasAttribute('data-edge')) { var f = a.closest('.code'); p.x = place(f).x + f.offsetWidth; }
      if (nar && (a.dataset.m === 'g' || (a.hasAttribute('data-wire') && a.dataset.m !== 'k'))) p.x = GUTTER;
      return {
        x: Math.round(p.x * 2) / 2, y: Math.round(p.y * 2) / 2,
        mode: a.dataset.mode || 'vhv', at: parseFloat(a.dataset.at) || 0.5,
        cut: a.hasAttribute('data-cut') || a.hasAttribute('data-gate') || a.hasAttribute('data-seal') || a.hasAttribute('data-seg'), gate: a.hasAttribute('data-gate'),
        seg: a.dataset.seg || '',
        gateEnd: a.dataset.gate === 'end', seal: a.hasAttribute('data-seal') ? a.dataset.seal || 'on' : '',
        start: a.hasAttribute('data-run-start'), node: a
      };
    });
  }

  /* Anchors to the corners of a line that only runs straight down or straight across. */
  function corners(pts) {
    var out = [{ x: pts[0].x, y: pts[0].y, cut: false }];
    for (var i = 1; i < pts.length; i++) {
      var a = out[out.length - 1], b = pts[i], dx = b.x - a.x, dy = b.y - a.y, end;
      if (Math.abs(dx) < 3) end = { x: a.x, y: b.y };
      else if (Math.abs(dy) < 3) end = { x: b.x, y: a.y };
      else {
        if (b.mode === 'vh') out.push({ x: a.x, y: b.y });
        else if (b.mode === 'hv') out.push({ x: b.x, y: a.y });
        else if (b.mode === 'hvh') { var mx = Math.round(a.x + dx * b.at); out.push({ x: mx, y: a.y }, { x: mx, y: b.y }); }
        else { var my = Math.round(a.y + dy * b.at); out.push({ x: a.x, y: my }, { x: b.x, y: my }); }
        end = { x: b.x, y: b.y };
      }
      end.cut = b.cut; end.gate = b.gate; end.gateEnd = b.gateEnd; end.seal = b.seal; end.seg = b.seg;
      out.push(end);
    }
    // drop a point that repeats, and a point in the middle of a straight stretch, unless the line is cut there
    var tidy = [];
    out.forEach(function (p) {
      var q = tidy[tidy.length - 1];
      if (q && Math.abs(q.x - p.x) < 0.5 && Math.abs(q.y - p.y) < 0.5) { q.cut = q.cut || p.cut; q.gate = q.gate || p.gate; q.gateEnd = q.gateEnd || p.gateEnd; q.seal = q.seal || p.seal; q.seg = q.seg || p.seg; return; }
      tidy.push(p);
    });
    return tidy.filter(function (p, i) {
      var a = tidy[i - 1], b = tidy[i + 1];
      if (!a || !b || p.cut) return true;
      return !((a.x === p.x && p.x === b.x) || (a.y === p.y && p.y === b.y));
    });
  }

  function pathOf(pts) {
    var s = 'M' + pts[0].x + ' ' + pts[0].y;
    for (var i = 1; i < pts.length - 1; i++) {
      var p = pts[i], a = pts[i - 1], b = pts[i + 1];
      var la = Math.abs(a.x - p.x) + Math.abs(a.y - p.y), lb = Math.abs(b.x - p.x) + Math.abs(b.y - p.y);
      if ((a.x === p.x && p.x === b.x) || (a.y === p.y && p.y === b.y)) { s += 'L' + p.x + ' ' + p.y; continue; }
      var r = Math.min(CORNER, la / 2, lb / 2);
      s += 'L' + r1(p.x + (a.x - p.x) / la * r) + ' ' + r1(p.y + (a.y - p.y) / la * r) +
           'Q' + p.x + ' ' + p.y + ' ' + r1(p.x + (b.x - p.x) / lb * r) + ' ' + r1(p.y + (b.y - p.y) / lb * r);
    }
    var z = pts[pts.length - 1];
    return s + 'L' + z.x + ' ' + z.y;
  }

  function buildWire() {
    if (!W.svg) {
      W.svg = svg('svg', { 'class': 'wire', 'aria-hidden': 'true', focusable: 'false', height: 1 });
      W.gBr = svg('g', {}); W.gMain = svg('g', {}); W.gSeal = svg('g', {}); W.gPulse = svg('g', { 'class': 'wire__pulse' });
      W.svg.appendChild(W.gBr); W.svg.appendChild(W.gMain); W.svg.appendChild(W.gSeal); W.svg.appendChild(W.gPulse);
      d.body.appendChild(W.svg);
      W.bead = el('span', 'wbead'); W.bead.setAttribute('aria-hidden', 'true');
      // what rides the line: the shared value, or on a page that says so, a reading of the line or a name
      var tag = $('[data-bead]');
      if ($('[data-clock], [data-mark]')) {
        W.bead.innerHTML = '<b data-read></b>'; W.bead.classList.add('wbead--tag', 'wbead--read');
      } else if (tag) {
        var name = tag.dataset.bead, b = el('b', '', name.charAt(0));
        b.appendChild(el('span', '', name.slice(1)));
        W.bead.appendChild(b); W.bead.classList.add('wbead--tag');
      } else W.bead.innerHTML = '<b><span class="num" data-stock></span></b>';
      W.bead.hidden = true;
      d.body.appendChild(W.bead);
    }
    while (W.gMain.firstChild) W.gMain.removeChild(W.gMain.firstChild);
    W.gSeal.textContent = '';
    W.gPulse.textContent = '';
    W.segs = []; W.ys = []; W.ls = []; W.total = 0; W.gapAt = -1;

    // the main line: one run, or two with the knot between them
    var runs = [], run = null, after = false, sealed = false, name = '';   // after: past a gate, where the line is pale while the gate is shut
    readAnchors('[data-wire]').forEach(function (a) {
      if (!run || a.start) { run = []; runs.push(run); }
      run.push(a);
    });
    runs.forEach(function (pts, ri) {
      if (pts.length < 2) return;
      var cs = corners(pts), piece = [cs[0]];
      for (var i = 1; i < cs.length; i++) {
        piece.push(cs[i]);
        if (cs[i].cut || i === cs.length - 1) {
          addSeg(piece, after, sealed, name); piece = [cs[i]];
          if (cs[i].seg) name = cs[i].seg === 'off' ? '' : cs[i].seg;   // a stretch with a name: a layer of a stack
          if (cs[i].gate) after = !cs[i].gateEnd;
          if (cs[i].seal) sealed = cs[i].seal !== 'off';
        }
      }
      if (ri === 0 && runs.length > 1) W.gapAt = W.total;
    });

    // the branches: short lines that leave the main one
    var old = {};
    W.branches.forEach(function (b) { old[b.name] = b.g.classList.contains('is-on'); });
    while (W.gBr.firstChild) W.gBr.removeChild(W.gBr.firstChild);
    W.branches = [];
    var groups = {}, order = [];
    readAnchors('[data-branch]').forEach(function (a) {
      var n = a.node.dataset.branch;
      if (!groups[n]) { groups[n] = []; order.push(n); }
      groups[n].push(a);
    });
    order.forEach(function (n) {
      var pts = groups[n]; if (pts.length < 2) return;
      var dstr = pathOf(corners(pts));
      var tone = pts[0].node.dataset.tone;   // a branch may be drawn in another tone: the old, slow way
      var g = svg('g', { 'class': 'wire__br' + (tone ? ' wire__br--' + tone : '') }), p = svg('path', { d: dstr });
      g.appendChild(p); W.gBr.appendChild(g);
      var len = p.getTotalLength();
      p.style.setProperty('--l', Math.ceil(len) + 1);
      var lit = pts[pts.length - 1].node.closest('[data-lit]');
      var b = { name: n, g: g, d: dstr, len: len, rev: pts.some(function (a) { return a.node.hasAttribute('data-rev'); }), lit: lit, y0: Math.min(pts[0].y, pts[pts.length - 1].y), y1: Math.max(pts[0].y, pts[pts.length - 1].y) };
      if (old[n] || (lit ? lit.classList.contains('is-on') : W.built)) g.classList.add('is-on');
      W.branches.push(b);
    });
    W.built = true;
  }

  /* One piece of the main line. A sealed piece is a tube: the same path twice, a wide one and a core of paper on it. */
  function addSeg(pts, after, sealed, name) {
    var dstr = pathOf(pts), p = svg('path', { d: dstr });
    var cls = (after ? 'after ' : '') + (sealed ? 'sealed ' : '') + (name ? 'seg seg--' + name : '');
    if (cls) p.setAttribute('class', cls.trim());
    W.gMain.appendChild(p);
    var len = p.getTotalLength();
    if (len < 0.5) { W.gMain.removeChild(p); return; }
    var core = sealed ? W.gSeal.appendChild(svg('path', { d: dstr, 'class': 'seal' })) : null;
    var seg = { el: p, core: core, d: dstr, len: len, start: W.total, v: -1, after: after };
    if (motion) [p, core].forEach(function (q) {
      if (q) { q.style.strokeDasharray = (len + 1) + ' ' + (len + 1); q.style.strokeDashoffset = len + 1; q.style.visibility = 'hidden'; }
    });
    for (var l = 0, last = -1; ; l += 8) {
      if (l > len) l = len;
      var y = p.getPointAtLength(l).y;
      if (W.ys.length && y < W.ys[W.ys.length - 1]) y = W.ys[W.ys.length - 1];
      W.ys.push(y); W.ls.push(W.total + l);
      if (l === len || l === last) break;
      last = l;
    }
    W.total += len;
    W.segs.push(seg);
  }

  /* How much of the line lies above the height y. */
  function lenAt(y) {
    var ys = W.ys, ls = W.ls, n = ys.length;
    if (!n || y <= ys[0]) return 0;
    if (y >= ys[n - 1]) return W.total;
    var lo = 0, hi = n - 1;
    while (hi - lo > 1) { var m = (lo + hi) >> 1; if (ys[m] <= y) lo = m; else hi = m; }
    var span = ys[hi] - ys[lo];
    return span > 0 ? ls[lo] + (ls[hi] - ls[lo]) * (y - ys[lo]) / span : ls[hi];
  }
  function pointAt(D) {
    var segs = W.segs;
    for (var i = 0; i < segs.length; i++) {
      var s = segs[i];
      if (D <= s.start + s.len || i === segs.length - 1) return s.el.getPointAtLength(clamp(D - s.start, 0, s.len));
    }
    return { x: 0, y: 0 };
  }
  function draw(D) {
    for (var i = 0; i < W.segs.length; i++) {
      var s = W.segs[i], v = clamp(D - s.start, 0, s.len);
      if (v === s.v) continue;
      s.v = v;
      s.el.style.strokeDashoffset = r1(s.len + 1 - v);
      s.el.style.visibility = v < 0.5 ? 'hidden' : 'visible';
      if (s.core) { s.core.style.strokeDashoffset = s.el.style.strokeDashoffset; s.core.style.visibility = s.el.style.visibility; }
    }
  }

  /* A short pulse along the part of the line that is on screen. */
  function pulse(quiet) {
    if (!motion || !W.built) return;
    var top = w.scrollY - 60, bot = w.scrollY + G.V + 60, lo = lenAt(top), hi = lenAt(bot);
    var shut = root.classList.contains('is-stopped');
    W.segs.forEach(function (s) {
      if (s.v < 2 || (shut && s.after)) return;
      var a = clamp(lo - s.start, 0, s.len), b = Math.min(s.v, clamp(hi - s.start, 0, s.len));
      if (b - a > 14) comet(s.d, s.len, a, b, false);
    });
    W.branches.forEach(function (b) {
      if (b.g.classList.contains('is-on') && b.y1 > top && b.y0 < bot) comet(b.d, b.len, 0, b.len, b.rev);
    });
    if (!quiet) [W.bead, K.bead].forEach(function (b) {
      if (b && !b.hidden && b.firstChild.animate) b.firstChild.animate(
        [{ transform: 'scale(1)' }, { transform: 'scale(1.5)' }, { transform: 'scale(1)' }], { duration: 460, easing: EASE });
    });
  }
  function comet(dstr, len, a, b, rev) {
    var DASH = 30, ms = clamp((b - a) / 0.95, 620, 1300);
    ['', 'core'].forEach(function (cls, i) {
      var p = svg('path', { d: dstr }), dash = i ? DASH - 14 : DASH;
      if (cls) p.setAttribute('class', cls);
      p.style.strokeDasharray = dash + ' ' + (len + dash + 20);
      var o0 = dash - (rev ? b : a) + (i ? 7 : 0), o1 = dash - (rev ? a : b) + (i ? 7 : 0);
      W.gPulse.appendChild(p);
      if (!p.animate) { p.remove(); return; }
      p.animate([{ strokeDashoffset: o0, opacity: 1 }, { opacity: 1, offset: 0.78 }, { strokeDashoffset: o1, opacity: 0 }],
        { duration: ms, easing: 'cubic-bezier(.3,0,.2,1)', fill: 'forwards' }).onfinish = function () { p.remove(); };
    });
  }

  /* ---------- 3. The scenes the page holds still ----------
     A page may hold one scene while the reader scrolls through it: the knot that is pulled straight, the lines of
     plumbing that are struck out, or the loop an agent and the compiler go round. The line of the page stops at its top and starts again at its bottom, and in
     between the scene draws a stretch of its own, K.len long, with the bead t along it. */

  var K = { on: false, len: 0, tA: 0, tB: 0, t: -1, bead: null, set: null };

  /* A line with rounded corners, as points close together. */
  function sample(cs, step, r) {
    var xs = [], ys = [], ls = [], L = 0;
    function push(x, y) { var n = xs.length; if (n) L += Math.hypot(x - xs[n - 1], y - ys[n - 1]); xs.push(x); ys.push(y); ls.push(L); }
    function line(x0, y0, x1, y1) {
      var n = Math.max(1, Math.round(Math.hypot(x1 - x0, y1 - y0) / step));
      for (var i = 1; i <= n; i++) push(x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n);
    }
    var px = cs[0].x, py = cs[0].y; push(px, py);
    for (var i = 1; i < cs.length; i++) {
      var c = cs[i], nx = cs[i + 1];
      if (!nx) { line(px, py, c.x, c.y); break; }
      var la = Math.hypot(c.x - px, c.y - py), lb = Math.hypot(nx.x - c.x, nx.y - c.y), rr = Math.min(r, la / 2, lb / 2);
      var ax = c.x + (px - c.x) / la * rr, ay = c.y + (py - c.y) / la * rr, bx = c.x + (nx.x - c.x) / lb * rr, by = c.y + (nx.y - c.y) / lb * rr;
      line(px, py, ax, ay);
      for (var k = 1; k <= 8; k++) { var u = k / 8, v = 1 - u; push(v * v * ax + 2 * v * u * c.x + u * u * bx, v * v * ay + 2 * v * u * c.y + u * u * by); }
      px = bx; py = by;
    }
    return { xs: xs, ys: ys, ls: ls, len: L };
  }

  function buildKnot() {
    var sec = $('#knot'); if (!sec) return;
    var stage = $('.knot__stage', sec), field = $('#knot-field'), labels = $$('.knot__labels li', field);
    var n = labels.length, nar = narrow();
    var fw = field.offsetWidth, fh = field.offsetHeight;
    var fLeft = field.offsetLeft + stage.offsetLeft;
    var fTop = motion ? field.offsetTop : field.offsetTop + stage.offsetTop;
    var yTop = -fTop, yBot = (motion ? stage.offsetHeight : sec.offsetHeight) - fTop;
    var cx = Math.round(fw / 2), gx = GUTTER - fLeft;
    $$('.knot__x', sec).forEach(function (a) { a.style.left = (nar ? GUTTER : fLeft + cx) + 'px'; });

    var z0, z1, cs;
    if (nar) {
      var t0 = 12, t1 = fh - 78;                 // the line comes in from the gutter and goes back to it
      cs = [{ x: gx, y: yTop }, { x: gx, y: t0 }, { x: cx, y: t0 }, { x: cx, y: t1 }, { x: gx, y: t1 }, { x: gx, y: yBot }];
      z0 = t0 + 30; z1 = t1 - 30;
    } else {
      cs = [{ x: cx, y: yTop }, { x: cx, y: yBot }];
      z0 = 64; z1 = fh - 72;
    }
    var S = sample(cs, 2.5, 18), N = S.xs.length;
    var sp = (z1 - z0) / n;
    var R = clamp(sp * 0.7, 18, 56);
    var side = nar ? [1, -1, 1, -1, 1, -1, 1, -1, 1, -1] : [1, -1, -1, 1, -1, 1, 1, -1, 1, -1];
    var kind = [0, 2, 1, 0, 2, 0, 1, 2, 0, 1];     // 0 one loop, 1 a coil of two, 2 a figure of eight
    var rf = [1, 0.78, 0.92, 1.08, 0.8, 1, 0.88, 0.82, 1.05, 0.9];
    var wf = [-0.5, 0.7, 0.35, -0.6, 0.75, -0.4, -0.65, 0.8, -0.45, 0.5];
    var loops = labels.map(function (li, j) {
      var k = j % 10, r = R * rf[k];
      return { y: z0 + (j + 0.5) * sp, s: side[k], r: r, kind: kind[k], h: sp * (kind[k] ? 0.47 : 0.4), wa: wf[k] * r * 0.9, w: 0, c: 0, li: li, cut: null };
    });
    // for every point of the line inside the knot: which loop it belongs to, and how far each loop pushes it
    var lj = new Int16Array(N), lx = new Float32Array(N), ly = new Float32Array(N), wm = new Float32Array(N * n), zn = new Uint8Array(N);
    var first = -1, last = -1;
    for (var i = 0; i < N; i++) {
      lj[i] = -1;
      var x = S.xs[i], y = S.ys[i];
      if (Math.abs(x - cx) > 0.01 || y < z0 || y > z1) continue;
      if (first < 0) first = i; last = i; zn[i] = 1;
      var fade = smooth((y - z0) / (sp * 0.5)) * smooth((z1 - y) / (sp * 0.5));
      for (var j = 0; j < n; j++) {
        var lp = loops[j], u = (y - lp.y) / (sp * 1.7);
        if (Math.abs(u) < 1) { var cb = Math.cos(Math.PI * u / 2); wm[i * n + j] = lp.wa * cb * cb * fade; }
        if (Math.abs(y - lp.y) <= lp.h) {
          var ph = (y - (lp.y - lp.h)) / (2 * lp.h), th = 2 * Math.PI * (lp.kind ? 2 : 1) * ph, rr = lp.r, sd = lp.s;
          if (lp.kind === 1) rr *= 1 - 0.42 * ph;
          if (lp.kind === 2 && ph > 0.5) { rr *= 0.7; sd = -sd; }
          lj[i] = j; lx[i] = sd * rr * (1 - Math.cos(th)); ly[i] = rr * Math.sin(th);
        }
        if (!lp.c && y >= lp.y) {
          lp.c = S.ls[i];
          for (var q = 0; q < n; q++) { var u2 = (y - loops[q].y) / (sp * 1.7); if (Math.abs(u2) < 1) { var c2 = Math.cos(Math.PI * u2 / 2); lp.w += loops[q].wa * c2 * c2 * fade; } }
        }
      }
    }
    field.style.setProperty('--lw', clamp(cx - 2 * R - (nar ? 20 : 28), 84, 236) + 'px');
    if (!K.bead) {
      K.bead = el('span', 'wbead'); K.bead.setAttribute('aria-hidden', 'true');
      K.bead.innerHTML = '<b><span class="num" data-stock></span></b>';
      K.bead.hidden = true; field.appendChild(K.bead);
      paint();
    }
    K.sec = sec; K.stage = stage; K.field = field; K.S = S; K.N = N; K.n = n; K.loops = loops; K.cx = cx; K.set = setKnot;
    K.lj = lj; K.lx = lx; K.ly = ly; K.wm = wm; K.zn = zn; K.tau = new Float32Array(n);
    K.sp = sp;
    K.len = S.len; K.tA = Math.max(0, S.ls[first] - 26); K.tB = Math.min(S.len, S.ls[last] + 26);
    K.pale = $('.knot__pale', field); K.bright = $('.knot__bright', field); K.count = $('.knot__count b', sec);
    K.on = motion; K.t = -1; K.shown = -1;
    setKnot(motion ? 0 : K.len);
  }

  /* Draw the knot with the bead t along it: every loop the bead has passed is pulled straight. */
  function setKnot(t) {
    if (!K.S || Math.abs(t - K.t) < 0.05) return;
    K.t = t;
    var S = K.S, N = K.N, n = K.n, tau = K.tau, loops = K.loops, left = 0, j, i;
    for (j = 0; j < n; j++) {
      var lp = loops[j];
      tau[j] = 1 - smooth((t - (lp.c - lp.h - K.sp * 0.5)) / (2 * lp.h + K.sp * 0.5));
      if (tau[j] > 0.5) left++;
      var cut = tau[j] <= 0.5;
      if (cut !== lp.cut) { lp.cut = cut; lp.li.classList.toggle('is-cut', cut); lp.li.classList.toggle('is-l', lp.s < 0); }
      var off = 30 + tau[j] * (2 * lp.r - 14 + Math.max(0, lp.s * lp.w));
      lp.li.style.transform = 'translate(' + r1(K.cx + lp.s * off) + 'px,' + r1(lp.y) + 'px) translate(' + (lp.s < 0 ? '-100%' : '0') + ',-50%)';
    }
    if (left !== K.shown) { K.shown = left; K.count.textContent = left; }
    K.sec.classList.toggle('is-done', left === 0 && tau[n - 1] < 0.02);

    var a = 'M', b = '', at = -1, bx = 0, by = 0, started = false;
    for (i = 0; i < N; i++) {
      var x = S.xs[i], y = S.ys[i], q = K.lj[i];
      if (K.zn[i]) {
        var push = 0;
        for (j = 0; j < n; j++) push += tau[j] * K.wm[i * n + j];
        x += push;
        if (q >= 0) { x += tau[q] * K.lx[i]; y += tau[q] * K.ly[i]; }
      }
      var pt = r1(x) + ' ' + r1(y);
      if (S.ls[i] <= t) { a += (i ? 'L' : '') + pt; bx = x; by = y; at = i; }
      else { b += (started ? 'L' : 'M' + r1(bx) + ' ' + r1(by) + 'L') + pt; started = true; }
    }
    K.bright.setAttribute('d', at > 0 ? a : '');
    K.pale.setAttribute('d', b);
    K.bead.style.transform = 'translate(' + r1(bx) + 'px,' + r1(by) + 'px)';
  }

  /* Lines of code struck out one by one, as the bead comes down past them. */
  function buildStrike() {
    var sec = $('#plumb'); if (!sec) return;
    var stage = $('.knot__stage', sec), field = $('.knot__field', sec), rows = $$('.plumb li', field);
    var fLeft = field.offsetLeft + stage.offsetLeft;
    var fTop = motion ? field.offsetTop : field.offsetTop + stage.offsetTop;
    var x = narrow() ? GUTTER - fLeft : 22;
    $$('.knot__x', sec).forEach(function (a) { a.style.left = (fLeft + x) + 'px'; });
    var box = field.getBoundingClientRect();
    K.ys = rows.map(function (li) { var r = li.getBoundingClientRect(); return r.top - box.top + r.height / 2; });
    K.rows = rows; K.x = x; K.yTop = -fTop; K.yBot = (motion ? stage.offsetHeight : sec.offsetHeight) - fTop;
    if (!K.bead) {
      K.bead = el('span', 'wbead'); K.bead.setAttribute('aria-hidden', 'true');
      K.bead.innerHTML = '<b><span class="num" data-stock></span></b>';
      K.bead.hidden = true; field.appendChild(K.bead);
      paint();
    }
    K.sec = sec; K.stage = stage; K.field = field; K.set = setStrike;
    K.len = K.yBot - K.yTop;
    K.tA = Math.max(0, K.ys[0] - 30 - K.yTop); K.tB = Math.min(K.len, K.ys[rows.length - 1] + 30 - K.yTop);
    K.pale = $('.knot__pale', field); K.bright = $('.knot__bright', field); K.count = $('.knot__count b', sec);
    K.on = motion; K.t = -1; K.shown = -1;
    rows.forEach(function (li) { li._cut = null; });
    setStrike(motion ? 0 : K.len);
  }
  function setStrike(t) {
    if (Math.abs(t - K.t) < 0.05) return;
    K.t = t;
    var y = K.yTop + t, left = 0;
    K.rows.forEach(function (li, i) {
      var cut = y >= K.ys[i]; if (!cut) left++;
      if (cut !== li._cut) { li._cut = cut; li.classList.toggle('is-cut', cut); }
    });
    if (left !== K.shown) { K.shown = left; K.count.textContent = left; }
    K.sec.classList.toggle('is-done', left === 0 && y >= K.ys[K.ys.length - 1] + 16);
    K.bright.setAttribute('d', t > 0.5 ? 'M' + r1(K.x) + ' ' + r1(K.yTop) + 'L' + r1(K.x) + ' ' + r1(y) : '');
    K.pale.setAttribute('d', 'M' + r1(K.x) + ' ' + r1(y) + 'L' + r1(K.x) + ' ' + r1(K.yBot));
    K.bead.style.transform = 'translate(' + r1(K.x) + 'px,' + r1(y) + 'px)';
  }

  /* A loop the bead goes round one and a half times. An agent writes, the compiler stops it at the bottom, the fix
     takes it round again, and the second time the compiler lets it out. The exchange beside it is shown message by
     message, each at the step that names it (data-at). */
  function buildLoop() {
    var sec = $('#loop'); if (!sec) return;
    var stage = $('.knot__stage', sec), field = $('.knot__field', sec), nar = narrow();
    var fw = field.offsetWidth, fh = field.offsetHeight;
    var fLeft = field.offsetLeft + stage.offsetLeft;
    var fTop = motion ? field.offsetTop : field.offsetTop + stage.offsetTop;
    var yTop = -fTop, yBot = (motion ? stage.offsetHeight : sec.offsetHeight) - fTop;
    var cx = Math.round(fw / 2), cy = Math.round(fh / 2), gx = GUTTER - fLeft;
    var R = Math.round(clamp(Math.min(fw / 2 - (nar ? 88 : 124), fh / 2 - (nar ? 34 : 70)), 40, 168));
    var top = cy - R, bot = cy + R, turn = 2 * Math.PI * R;
    $$('.knot__x', sec).forEach(function (a) { a.style.left = (nar ? GUTTER : fLeft + cx) + 'px'; });
    field.style.setProperty('--r', R + 'px');

    var xs = [], ys = [], ls = [], L = 0;
    function push(x, y) { var n = xs.length; if (n) L += Math.hypot(x - xs[n - 1], y - ys[n - 1]); xs.push(x); ys.push(y); ls.push(L); }
    function run(cs) { var S = sample(cs, 2.5, 14); for (var i = 0; i < S.xs.length; i++) push(S.xs[i], S.ys[i]); }
    // in from the top (on a narrow screen, from the gutter), round one and a half times, out at the bottom
    run(nar ? [{ x: gx, y: yTop }, { x: gx, y: top - 24 }, { x: cx, y: top - 24 }, { x: cx, y: top }] : [{ x: cx, y: yTop }, { x: cx, y: top }]);
    var c0 = L, n = Math.ceil(1.5 * turn / 2.5);
    for (var i = 1; i <= n; i++) { var a = (i / n) * 3 * Math.PI - Math.PI / 2; push(cx + R * Math.cos(a), cy + R * Math.sin(a)); }
    var c1 = L;
    run(nar ? [{ x: cx, y: bot }, { x: cx, y: bot + 24 }, { x: gx, y: bot + 24 }, { x: gx, y: yBot }] : [{ x: cx, y: bot }, { x: cx, y: yBot }]);

    if (!K.bead) {
      K.bead = el('span', 'wbead'); K.bead.setAttribute('aria-hidden', 'true');
      K.bead.innerHTML = '<b><span class="num" data-stock></span></b>';
      K.bead.hidden = true; field.appendChild(K.bead);
      paint();
    }
    K.sec = sec; K.stage = stage; K.field = field; K.set = setLoop;
    K.xs = xs; K.ys = ys; K.ls = ls; K.len = L;
    // the steps: the agent at three o'clock, the compiler at six, the fix at nine, then the agent and the compiler again
    K.marks = [0.25, 0.5, 0.75, 1.25, 1.5].map(function (u) { return c0 + u * turn - 8; });
    K.tA = Math.max(0, c0 - 30); K.tB = Math.min(L, c1 + 40);
    K.pale = $('.knot__pale', field); K.bright = $('.knot__bright', field); K.count = $('.knot__count b', sec);
    K.word = $('.loop__now', field); K.words = (field.dataset.words || '').split(' ');
    K.msgs = $$('.chat--steps > *', sec); K.chat = $('.chat--steps', sec);
    K.turnAt = Number(sec.dataset.turnAt) || 0;
    K.on = motion; K.t = -1; K.shown = -1;
    setLoop(motion ? 0 : K.len);
  }
  function setLoop(t) {
    if (Math.abs(t - K.t) < 0.05) return;
    K.t = t;
    var xs = K.xs, ys = K.ys, ls = K.ls, N = xs.length, a = 'M', b = '', bx = xs[0], by = ys[0], at = -1, started = false, i;
    for (i = 0; i < N; i++) {
      var pt = r1(xs[i]) + ' ' + r1(ys[i]);
      if (ls[i] <= t) { a += (i ? 'L' : '') + pt; bx = xs[i]; by = ys[i]; at = i; }
      else { b += (started ? 'L' : 'M' + r1(bx) + ' ' + r1(by) + 'L') + pt; started = true; }
    }
    if (at >= 0 && at < N - 1 && ls[at + 1] > ls[at]) {   // the bead between two points of the line
      var f = (t - ls[at]) / (ls[at + 1] - ls[at]);
      bx += (xs[at + 1] - bx) * f; by += (ys[at + 1] - by) * f;
      a += 'L' + r1(bx) + ' ' + r1(by);
    }
    K.bright.setAttribute('d', at > 0 ? a : '');
    K.pale.setAttribute('d', b);
    K.bead.style.transform = 'translate(' + r1(bx) + 'px,' + r1(by) + 'px)';

    var k = 0; while (k < K.marks.length && t >= K.marks[k]) k++;
    if (k === K.shown) return;
    K.shown = k;
    K.sec.setAttribute('data-step', k);
    K.sec.classList.toggle('is-done', k === K.marks.length);
    K.word.textContent = k ? K.words[k - 1] || '' : '';
    K.count.textContent = K.turnAt && k >= K.turnAt ? 1 : 0;
    var last = null, g = '';
    K.msgs.forEach(function (m) { if (Number(m.dataset.at) <= k) { last = m; g = m.dataset.g; } });
    K.msgs.forEach(function (m) {
      var shown = Number(m.dataset.at) <= k;
      m.classList.toggle('is-shown', shown);
      m.classList.toggle('is-now', shown && m.dataset.g === g);
    });
    // a short window keeps the newest message in sight, like a terminal
    K.chat.scrollTop = last ? Math.max(0, last.offsetTop + last.offsetHeight - K.chat.clientHeight) : 0;
  }

  /* ---------- 4. The scroll loop ---------- */

  var G = { V: w.innerHeight, docH: 0, knotTop: 0, knotBottom: 0, pinLen: 0, lits: [], marks: [], readOut: [], read: null, width: w.innerWidth };
  var X = 0, Xt = 0, lastT = 0, ticking = false, headY = -1, beadOn = null;

  function measure() {
    G.docH = Math.max(d.body.scrollHeight, root.scrollHeight);
    if (K.sec) {
      G.knotTop = place(K.sec).y; G.knotBottom = G.knotTop + K.sec.offsetHeight;
      G.pinLen = K.sec.offsetHeight - K.stage.offsetHeight;
    }
    G.lits = $$('[data-lit]').map(function (n) {
      var off = parseFloat(n.dataset.lit), node = n.querySelector(':scope > .node');
      var y = node ? place(node).y + 8 : place(n).y + (isNaN(off) ? Math.min(n.offsetHeight * 0.5, 64) : off);
      return { el: n, y: y, on: n.classList.contains('is-on'), seen: n.classList.contains('is-on') };
    });
    // a page may write on the line: times in seconds (data-clock) or names (data-mark), which the bead then reads
    G.marks = G.lits.filter(function (it) { return it.el.hasAttribute('data-clock') || it.el.hasAttribute('data-mark'); }).map(function (it) { return { y: it.y, t: it.el.dataset.clock, s: it.el.dataset.mark }; });
    G.readOut = $$('[data-read]'); G.read = null;
    if (G.marks.length) reading(headY);
  }

  /* What the bead reads where the head of the line is: the name of the last mark it passed, or, between two times,
     the time in between, as a stopwatch. */
  function reading(y) {
    var c = G.marks, n = c.length, i = 0, out;
    while (i < n - 1 && y >= c[i + 1].y) i++;
    if (c[i].s != null) out = c[i].s;
    else {
      var t = Number(c[i].t);
      if (i < n - 1 && y > c[i].y) t += (Number(c[i + 1].t) - t) * (y - c[i].y) / Math.max(1, c[i + 1].y - c[i].y);
      t = Math.round(t);
      out = Math.floor(t / 60) + ':' + ('0' + t % 60).slice(-2);
    }
    if (out === G.read) return;
    G.read = out;
    G.readOut.forEach(function (o) { o.textContent = out; });
  }

  /* Where the head of the line should be, as a length, for this scroll position.
     The knot counts as a stretch of the line of its own, between the two runs. */
  function target() {
    var s = w.scrollY, V = G.V, max = Math.max(1, G.docH - V);
    var f = 0.9 - (0.9 - HEAD) * clamp(s / (0.6 * V), 0, 1);
    if (s > max - V) f = HEAD + (1 - HEAD) * clamp((s - (max - V)) / V, 0, 1);
    var T = s + f * V;
    if (!K.on || W.gapAt < 0 || T <= G.knotTop) return lenAt(T);
    if (T >= G.knotBottom) return lenAt(T) + K.len;
    var a0 = G.knotTop - HEAD * V, p0 = G.knotTop, p1 = G.knotTop + G.pinLen, e1 = G.knotBottom - HEAD * V, t;
    if (s <= p0) t = K.tA * clamp((s - a0) / Math.max(1, p0 - a0), 0, 1);                    // the scene slides in
    else if (s <= p1) t = K.tA + (K.tB - K.tA) * clamp((s - p0) / Math.max(1, (p1 - p0) * 0.84), 0, 1);   // held: pull
    else t = K.tB + (K.len - K.tB) * clamp((s - p1) / Math.max(1, e1 - p1), 0, 1);             // it lets go
    return W.gapAt + t;
  }

  function light(item, on) {
    var n = item.el, first = on && !item.seen;
    item.on = on; if (on) item.seen = true;
    n.classList.toggle('is-on', on);
    if (n.dataset.for) { var ln = $('[data-line="' + n.dataset.for + '"]'); if (ln) ln.classList.toggle('is-on', on); }
    if (n.dataset.step != null) { var row = $('#trace [data-t="' + n.dataset.step + '"]'); if (row) row.classList.toggle('is-on', on); }
    W.branches.forEach(function (b) { if (b.lit === n) b.g.classList.toggle('is-on', on); });
    if (n.hasAttribute('data-event')) replayScroll();
    if (first) {
      var chat = $('[data-chat]', n); if (chat) playChat(chat);
      $$('[data-count]', n).forEach(countUp);
    }
  }

  function apply() {
    var D = X, t = 0, inKnot = false;
    if (K.on && W.gapAt >= 0 && X > W.gapAt) {
      if (X < W.gapAt + K.len) { D = W.gapAt; t = X - W.gapAt; inKnot = true; }
      else { D = X - K.len; t = K.len; }
    }
    draw(D);
    if (K.on) K.set(t);
    var y;
    if (inKnot) y = G.knotTop;
    else {
      var p = pointAt(D); y = p.y;
      W.bead.style.transform = 'translate3d(' + r1(p.x) + 'px,' + r1(p.y) + 'px,0)';
    }
    if (inKnot !== beadOn) { beadOn = inKnot; W.bead.hidden = inKnot; if (K.bead) K.bead.hidden = !inKnot; }
    if (y !== headY) {
      headY = y;
      if (G.marks.length) reading(y);
      for (var i = 0; i < G.lits.length; i++) {
        var it = G.lits[i], on = y >= it.y - 0.5;
        if (on !== it.on) light(it, on);
      }
    }
  }

  function frame(now) {
    ticking = false;
    var dt = lastT ? Math.min(64, now - lastT) : 16;
    Xt = target();
    X += (Xt - X) * (1 - Math.exp(-dt / 115));
    if (Math.abs(Xt - X) < 0.4) X = Xt;
    apply();
    if (X !== Xt) { lastT = now; tick(); } else lastT = 0;
  }
  function tick() { if (!ticking) { ticking = true; requestAnimationFrame(frame); } }

  /* Everything that depends on the size of things. */
  function rebuild(first) {
    buildKnot();
    buildStrike();
    buildLoop();
    buildWire();
    measure();
    if (motion) {
      Xt = target();
      if (!first) X = Xt;
      headY = -1; beadOn = null;
      apply();
      tick();
    } else {
      // no motion: the whole line is there, every scene is in its finished state
      var end = pointAt(W.total);
      W.bead.hidden = false;
      W.bead.style.transform = 'translate(' + r1(end.x) + 'px,' + r1(end.y) + 'px)';
      G.lits.forEach(function (it) { it.el.classList.add('is-on'); });
      W.branches.forEach(function (b) { b.g.classList.add('is-on'); });
      replayScroll();
      if (G.marks.length) reading(Infinity);
    }
  }

  /* ---------- 5. The small demos ---------- */

  function copyText(btn) {
    var text = btn.dataset.copy, label = btn.dataset.copyLabel || 'Copy';
    function done(ok) {
      btn.textContent = ok ? 'Copied' : 'Select it and copy';
      btn.classList.toggle('is-done', ok);
      clearTimeout(btn._t);
      btn._t = setTimeout(function () { btn.textContent = label; btn.classList.remove('is-done'); }, 1800);
    }
    function byHand() {
      try {
        var ta = el('textarea'); ta.value = text; ta.setAttribute('readonly', '');
        ta.style.cssText = 'position:fixed;left:-999px;top:0;opacity:0';
        d.body.appendChild(ta); ta.select();
        var ok = d.execCommand('copy');
        ta.remove(); btn.focus(); done(ok);
      } catch (e) { done(false); }
    }
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(function () { done(true); }, byHand);
        return;
      }
    } catch (e) {}
    byHand();
  }

  function menu() {
    var open = $('#menu-open'), close = $('#menu-close'), sheet = $('#sheet');
    if (!open || !sheet) return;
    function show(on) {
      sheet.hidden = !on;
      open.setAttribute('aria-expanded', on ? 'true' : 'false');
      root.style.overflow = on ? 'hidden' : '';
      (on ? close : open).focus();
    }
    open.addEventListener('click', function () { show(true); });
    close.addEventListener('click', function () { show(false); });
    sheet.addEventListener('click', function (e) { if (e.target.closest('a')) { sheet.hidden = true; open.setAttribute('aria-expanded', 'false'); root.style.overflow = ''; } });
    d.addEventListener('keydown', function (e) {
      if (sheet.hidden) return;
      if (e.key === 'Escape') { show(false); return; }
      if (e.key !== 'Tab') return;
      var f = $$('a, button', sheet), a = f[0], z = f[f.length - 1];
      if (e.shiftKey && d.activeElement === a) { e.preventDefault(); z.focus(); }
      else if (!e.shiftKey && d.activeElement === z) { e.preventDefault(); a.focus(); }
    });
    w.addEventListener('resize', function () { if (!sheet.hidden && !narrow()) show(false); });
  }

  function pick(group, attr, fn) {
    $$('[' + attr + ']', group).forEach(function (b) {
      if (b.tagName !== 'BUTTON') return;
      b.addEventListener('click', function () {
        $$('button[' + attr + ']', group).forEach(function (o) { o.setAttribute('aria-pressed', o === b ? 'true' : 'false'); });
        fn(b.getAttribute(attr));
      });
    });
  }

  function demos() {
    // the screen in three stylesheets
    var frame = $('#frame');
    if (frame) pick(frame, 'data-theme-pick', function (v) { frame.setAttribute('data-theme', v); });

    // who is looking
    var viewer = $('#viewer'), note = $('#viewer-note');
    var notes = {
      self: 'All five fields arrive. It is her own row.',
      staff: 'Three fields arrive. The librarian learns who has the book, and nothing else about her.',
      any: 'Two fields arrive. The other three were never sent.'
    };
    if (viewer) pick($('.picks', viewer), 'data-who', function (v) { viewer.setAttribute('data-who', v); note.textContent = notes[v]; });

    // forget
    var fb = $('#forget-btn'), copies = fb && (fb.dataset.scope === 'page' ? $('#main') : $('.copies'));
    if (fb) fb.addEventListener('click', function () {
      var gone = copies.classList.toggle('is-gone');
      fb.textContent = gone ? fb.dataset.back : fb.dataset.go;
      if (fb.dataset.scope === 'page') root.classList.toggle('is-forgotten', gone);
      $$('[data-gone]').forEach(function (n) { n.hidden = !gone; });
      $$('[data-copies]').forEach(function (n) { n.textContent = gone ? 0 : $$('.pd', copies).length; });
    });
    $$('[data-copies]').forEach(function (n) { n.textContent = $$('.pd', copies).length; });

    // the log, read up to a line
    var range = $('#replay-at'), out = $('#replay-out'), evs = $$('#replay .tl__log li');
    function replay(at) {
      var vals = { tea: 0, rice: 0, salt: 0 };
      evs.forEach(function (li, i) {
        var past = i < at;
        li.classList.toggle('is-past', past);
        li.classList.toggle('is-last', i === at - 1);
        if (past) { var kv = li.dataset.set.split('='); vals[kv[0]] = Number(kv[1]); }
      });
      Object.keys(vals).forEach(function (k) {
        var dd = $('[data-key="' + k + '"]'); if (!dd) return;
        dd.style.setProperty('--v', vals[k]); $('b', dd).textContent = vals[k];
      });
      out.textContent = at ? $('time', evs[at - 1]).textContent : 'the start';
      range.setAttribute('aria-valuetext', at ? out.textContent + ', after ' + $('code', evs[at - 1]).textContent : 'the start, before any event');
    }
    if (range) {
      range.addEventListener('input', function () { replay(Number(range.value)); });
      evs.forEach(function (li) { $('button', li).addEventListener('click', function () { range.value = this.dataset.at; replay(Number(range.value)); }); });
      replay(Number(range.value));
    }

    // the modules: a layer is yours or a module's, and every button of a layer says the same. All of them are Skelpy One
    var plugs = $$('button[data-piece]'), sum = $('#stack-sum'), lastOn = 'front', layers = [];
    plugs.forEach(function (p) { if (layers.indexOf(p.dataset.piece) < 0) layers.push(p.dataset.piece); });
    function one(piece) { return plugs.filter(function (p) { return p.dataset.piece === piece; })[0]; }
    function taken(piece) { return one(piece).getAttribute('aria-pressed') === 'true'; }
    function stack() {
      var on = layers.filter(taken);
      var whole = on.length === layers.length;
      if (whole) sum.innerHTML = '<b>Skelpy One.</b> One program, one compiler, one binary.';
      else if (!on.length) sum.textContent = 'Your whole stack, exactly as it is. Skelpy waits beside it.';
      else {
        var parts = layers.map(function (n) {
          return taken(n) ? '<b>' + $('.plug__s', one(n)).textContent + '</b>' : $('.plug__y', one(n)).textContent;
        });
        var s = parts.join(', ') + '.';
        sum.innerHTML = s.charAt(0) === '<' ? s : s.charAt(0).toUpperCase() + s.slice(1);
      }
      var show = whole ? 'one' : on.indexOf(lastOn) >= 0 ? lastOn : (on[0] || 'none');
      $$('[data-note]').forEach(function (n) { n.hidden = n.dataset.note !== show; });
      mark();
    }
    // what is still yours, for the stretches of the line and the layers that are drawn by it
    function mark() { root.setAttribute('data-yours', layers.filter(function (n) { return !taken(n); }).join(' ')); }
    function setPlug(piece, on) {
      plugs.forEach(function (p) { if (p.dataset.piece === piece) p.setAttribute('aria-pressed', on ? 'true' : 'false'); });
      if (on) lastOn = piece;
    }
    plugs.forEach(function (p) {
      p.addEventListener('click', function () { setPlug(p.dataset.piece, !taken(p.dataset.piece)); stack(); pulse(true); });
    });
    // every layer at once: all of them to Skelpy, one after the other, or all of them back
    $$('button[data-take]').forEach(function (b) {
      b.addEventListener('click', function () {
        if (b.dataset.take === 'all') layers.forEach(function (n, i) { setTimeout(function () { setPlug(n, true); stack(); }, motion ? i * 90 : 0); });
        else { layers.forEach(function (n) { setPlug(n, false); }); stack(); }
      });
    });
    if (layers.length) mark();

    // the exchange between an agent and the compiler
    var again = $('#term-again');
    if (again) { if (motion) again.addEventListener('click', function () { playChat($('[data-chat]')); }); else again.hidden = true; }
  }

  /* A choice among panes: the buttons of a group (data-opt) show the panes that name them (data-pane). A group with
     data-stops is a gate on the line: every choice but the one it names shuts it, and the line below goes pale. */
  function picks() {
    $$('[data-pick]').forEach(function (group) {
      function set(key, loud) {
        group.setAttribute('data-on', key);
        $$('button[data-opt]', group).forEach(function (b) { b.setAttribute('aria-pressed', b.dataset.opt === key ? 'true' : 'false'); });
        $$('[data-pane]', group).forEach(function (pane) { pane.classList.toggle('is-shown', pane.dataset.pane.split(' ').indexOf(key) >= 0); });
        if (!group.hasAttribute('data-stops')) return;
        var shut = key !== group.dataset.stops;
        root.classList.toggle('is-stopped', shut);
        if (loud && !shut) pulse();
      }
      $$('button[data-opt]', group).forEach(function (b) { b.addEventListener('click', function () { set(b.dataset.opt, true); }); });
      set(group.dataset.on || $('button[data-opt]', group).dataset.opt, false);
    });
  }

  /* A client that goes offline. It keeps the last value it saw, queues its calls, and shows what each would do. Back
     online the calls run in order against the real value, and the ones that can no longer run come back refused. */
  function offline() {
    var sw = $('#off-switch'); if (!sw) return;
    var li = sw.closest('li'), n = $('#off-n'), call = $('#off-buy'), q = $('#off-q'), st = $('#off-state'), log = $('#off-log');
    var off = false, queue = 0, seen = 0;
    function calls(k) { return k + (k === 1 ? ' call' : ' calls'); }
    function show() {
      li.classList.toggle('is-off', off);
      sw.setAttribute('aria-pressed', off ? 'true' : 'false');
      sw.textContent = off ? sw.dataset.on : sw.dataset.off;
      st.textContent = off ? 'offline' : 'online';
      q.textContent = calls(queue) + ' waiting';
      if (!off) return;
      call.textContent = seen > 0 ? 'Buy' : 'sold out';
      call.setAttribute('aria-disabled', seen > 0 ? 'false' : 'true');
    }
    sw.addEventListener('click', function () {
      off = !off;
      if (off) {
        // the page stops writing to this phone: it holds what its view last gave it
        seen = state.stock; queue = 0;
        n.removeAttribute('data-stock'); call.removeAttribute('data-buy');
        log.textContent = 'Offline. The phone keeps the last value it saw, ' + seen + '. Buy here, or on another device.';
      } else {
        var ran = Math.min(queue, state.stock), no = queue - ran;
        for (var i = 0; i < ran; i++) { state.stock -= 1; state.events += 1; note(); }
        n.setAttribute('data-stock', ''); call.setAttribute('data-buy', 'the phone, back online');
        log.textContent = !queue ? 'Back online. Nothing was waiting, and the phone shows what every window shows.'
          : !no ? 'Back online. The server ran ' + calls(ran) + ', each behind the same allow. Every window shows ' + state.stock + '.'
          : 'Back online. The server ran ' + ran + ' and refused ' + no + ': sold out while the phone was away. A refusal comes back as a refusal.';
        queue = 0;
        paint();
        if (ran) { pulse(); blink(); send('state'); }
      }
      show();
    });
    // online, the page runs the call like any other; offline it waits here
    call.addEventListener('click', function () {
      if (!off || seen <= 0) return;
      seen -= 1; queue += 1; flip(n, seen);
      log.textContent = calls(queue) + (queue === 1 ? ' waits' : ' wait') + '. The phone shows ' + seen + ': a preview, worked out on the device.';
      show();
    });
  }

  /* A log read by scrolling: the events the line has passed make the state beside them. */
  function replayScroll() {
    var box = $('[data-scroll-log]'); if (!box) return;
    var vals = {}, last = null, n = 0;
    $$('[data-event]').forEach(function (li) {
      if (!li.classList.contains('is-on')) return;
      var kv = li.dataset.event.split('='); vals[kv[0]] = Number(kv[1]); last = li; n++;
    });
    $$('dd[data-key]', box).forEach(function (dd) { var v = vals[dd.dataset.key] || 0; dd.style.setProperty('--v', v); $('b', dd).textContent = v; });
    var out = $('output', box); if (out) out.textContent = last ? $('time', last).textContent : 'the start';
    $$('[data-read]', box).forEach(function (c) { c.textContent = n; });
  }

  var chatT = [];
  function playChat(chat) {
    if (!chat || !motion) return;
    chatT.forEach(clearTimeout); chatT = [];
    var rows = $$(':scope > *', chat);
    rows.forEach(function (r) { r.classList.remove('is-shown'); });
    chat.classList.add('is-playing');
    rows.forEach(function (r, i) { chatT.push(setTimeout(function () { r.classList.add('is-shown'); }, 160 + i * 420)); });
  }

  function countUp(b) {
    if (!motion) return;
    var to = Number(b.dataset.count), t0 = 0;
    function step(now) {
      if (!t0) t0 = now;
      var k = clamp((now - t0) / 1100, 0, 1), e = 1 - Math.pow(1 - k, 4);
      b.textContent = Math.max(1, Math.round(to * e)).toLocaleString('en-US');
      if (k < 1) requestAnimationFrame(step);
    }
    requestAnimationFrame(step);
  }

  function watch() {
    var nav = $('#nav'), stuck = false;
    w.addEventListener('scroll', function () {
      var s = w.scrollY > 8;
      if (s !== stuck) { stuck = s; nav.classList.toggle('is-stuck', s); }
      if (motion) tick();
    }, { passive: true });

    var rises = $$('.rise');
    if (!('IntersectionObserver' in w)) { rises.forEach(function (n) { n.classList.add('is-in'); }); return; }

    // headings come in once, as they arrive
    var io = new IntersectionObserver(function (es) {
      es.forEach(function (e) { if (e.isIntersecting) { e.target.classList.add('is-in'); io.unobserve(e.target); } });
    }, { rootMargin: '0px 0px -10% 0px', threshold: 0.12 });
    rises.forEach(function (n) { io.observe(n); });

    // the section you are in, in the nav
    var links = {};
    $$('.nav__links a[href^="#"]').forEach(function (a) { links[a.getAttribute('href').slice(1)] = a; });
    var io2 = new IntersectionObserver(function (es) {
      es.forEach(function (e) {
        var a = links[e.target.id]; if (!a) return;
        if (e.isIntersecting) { $$('.nav__links a[aria-current]').forEach(function (o) { o.removeAttribute('aria-current'); }); a.setAttribute('aria-current', 'true'); }
        else a.removeAttribute('aria-current');
      });
    }, { rootMargin: '-45% 0px -50% 0px' });
    $$('main section[id]').forEach(function (s) { io2.observe(s); });

    // the pill steps aside where the page already shows the value large
    var pill = $('#pill'), seen = new Set(), stage = $('.hero__stage');
    var io3 = new IntersectionObserver(function (es) {
      es.forEach(function (e) { if (e.isIntersecting) seen.add(e.target); else seen.delete(e.target); });
      if (pill) pill.classList.toggle('is-away', seen.size > 0);
    }, { threshold: 0.25 });
    [stage, $('.install__left')].concat($$('[data-shows-value]')).forEach(function (n) { if (n) io3.observe(n); });

    // until somebody presses buy, the first screen keeps a slow pulse; never out of view, never in a hidden tab
    if (motion && stage) setInterval(function () {
      if (d.hidden || !seen.has(stage) || state.events > 1) return;
      pulse(true);
    }, 3400);
  }

  function sizes() {
    var t = 0;
    function later(ms) { clearTimeout(t); t = setTimeout(function () { rebuild(false); }, ms); }
    w.addEventListener('resize', function () {
      var wid = w.innerWidth, hgt = w.innerHeight;
      if (wid === G.width && narrow() && 'ontouchstart' in w) return;   // a phone showing or hiding its bars
      if (wid === G.width && hgt === G.V) return;
      G.width = wid; G.V = hgt;
      later(120);
    });
    w.addEventListener('load', function () { later(0); });
    if (d.fonts && d.fonts.ready) d.fonts.ready.then(function () { later(0); });
    if ('ResizeObserver' in w) {
      var h0 = -1;
      new ResizeObserver(function (es) {
        var h = Math.round(es[0].contentRect.height);
        if (h0 >= 0 && h !== h0) later(80);
        h0 = h;
      }).observe($('#main'));
    }
  }

  /* ---------- Start ---------- */

  function boot() {
    d.addEventListener('click', function (e) {
      var b = e.target.closest('button'); if (!b) return;
      if (b.hasAttribute('data-buy')) buy(b.dataset.buy, b);
      else if (b.hasAttribute('data-reset')) reset();
      else if (b.hasAttribute('data-copy')) copyText(b);
      else if (b.hasAttribute('data-own')) ownAt(b);
    });
    recall();
    if ($('[data-gate="stop"]')) root.classList.add('is-stopped');
    paint();
    demos();
    picks();
    offline();
    menu();
    rebuild(true);
    paint();
    if (motion) setTimeout(function () { W.branches.forEach(function (b) { if (!b.lit) b.g.classList.add('is-on'); }); }, 900);
    watch();
    sizes();
    listen();
    // the value was changed on a page before this one: say once that this page has it
    if (state.stock !== START && state.events > (state.told | 0)) toast('stock = ' + state.stock + '. You changed it before you came here, and this page already knows.');
    state.told = state.events; keep();
    w.__wireOK = true;
  }

  try { boot(); }
  catch (err) {
    root.classList.remove('wired');
    setTimeout(function () { throw err; });
  }
})();
