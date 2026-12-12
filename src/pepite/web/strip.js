// The filmstrip: thumbnails and the clock ruler, saved clips and tags, the playhead and the clip being
// cut, and what the mouse does on it (seek, drag the clip's edges, wheel to zoom, hover to peek).

import { $ } from './dom.js';
import { evText, eventNear } from './events.js';
import { seek, v } from './player.js';
import { LAYOUT, s, clockAt, emit, hasClip, isZoomed, on, pieceAt, pushSel, savedClips, setView, span, thumbUrl, toPct } from './state.js';

const strip = $('strip');
export const width = () => strip.clientWidth;
export const timeAt = clientX => {
  const r = strip.getBoundingClientRect();
  return s.view.a + Math.min(1, Math.max(0, (clientX - r.left) / r.width)) * span();
};

// ---------- thumbnails and ruler ----------
function tiles() {
  const box = $('tiles'), ruler = $('ruler');
  if (!s.info || !s.dur) { box.innerHTML = ''; ruler.innerHTML = ''; return; }
  const starts = s.info.starts, view = s.view;
  const w = strip.clientWidth, h = strip.clientHeight, tileW = Math.round(h * 16 / 9);
  const pxPerSec = w / span(), want = [];
  const pieceW = i => ((starts[i + 1] ?? s.dur) - starts[i]) * pxPerSec;
  const first = Math.max(0, pieceAt(view.a));
  if (starts.length && pieceW(first) >= tileW) {
    // zoomed in: one tile per piece, where the piece is
    for (let k = first; k < starts.length && starts[k] < view.b; k++) {
      want.push({ k, x: (starts[k] - view.a) * pxPerSec, w: pieceW(k) });
    }
  } else {
    // zoomed out: evenly spaced tiles, each showing the piece under its middle
    const n = Math.ceil(w / tileW);
    for (let i = 0; i < n; i++) {
      const k = pieceAt(view.a + (i + .5) * tileW / pxPerSec);
      if (k >= 0) want.push({ k, x: i * tileW, w: tileW });
    }
  }
  while (box.children.length > want.length) box.lastChild.remove();
  while (box.children.length < want.length) { const im = document.createElement('img'); im.alt = ''; box.appendChild(im); }
  want.forEach((t, i) => {
    const im = box.children[i], url = thumbUrl(t.k);
    if (im.dataset.u !== url) { im.dataset.u = url; im.src = url; }
    im.style.left = t.x + 'px'; im.style.width = Math.ceil(t.w) + 'px';
  });
  // ruler: clock times, on round minutes or seconds of the day
  const steps = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200];
  const step = steps.find(x => x * pxPerSec >= 76) || 7200;
  let t = Math.ceil(view.a / step) * step;
  if (s.info.t0) {
    const d = new Date(s.info.t0 * 1000), sod = d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds() + d.getMilliseconds() / 1000;
    t = Math.ceil((sod + view.a) / step) * step - sod;
  }
  ruler.innerHTML = '';
  for (; t <= view.b; t += step) {
    if ((t - view.a) * pxPerSec > w - 50) break;  // a label here would be cut by the edge
    const sp = document.createElement('span');
    sp.style.left = toPct(t) + '%'; sp.textContent = clockAt(t, step < 60);
    ruler.appendChild(sp);
  }
}

// ---------- saved clips and tags ----------
function marks() {
  const box = $('marks');
  box.innerHTML = '';
  if (!s.dur) return;
  for (const c of savedClips()) {
    if (c.b < s.view.a || c.a > s.view.b) continue;
    const d = document.createElement('div'), a = Math.max(0, toPct(c.a)), b = Math.min(100, toPct(c.b));
    d.className = 'done'; d.style.left = a + '%'; d.style.width = (b - a) + '%';
    if ((b - a) / 100 * strip.clientWidth > 70) { const name = document.createElement('span'); name.textContent = 'clip: ' + c.name; d.appendChild(name); }
    box.appendChild(d);
  }
  for (const e of s.events) {
    if (e.kind !== 'tag' || e.t < s.view.a || e.t > s.view.b) continue;
    const f = document.createElement('div');
    f.className = 'flag'; f.style.left = toPct(e.t) + '%';
    box.appendChild(f);
  }
}

// ---------- playhead and the clip being cut ----------
function overlay() {
  const ct = v.currentTime || 0, { sel, view } = s, has = hasClip(), lone = sel.a != null && sel.b == null;
  strip.classList.toggle('zoomed', isZoomed());
  $('head').style.left = toPct(ct) + '%';
  $('head').hidden = !s.dur || ct < view.a || ct > view.b;
  const inView = has && sel.b > view.a && sel.a < view.b;  // a clip elsewhere must not dim the whole strip
  $('sel').hidden = !has;
  $('hIn').hidden = !inView || sel.a < view.a;
  $('hOut').hidden = !inView || sel.b > view.b;
  $('dimL').hidden = $('dimR').hidden = !inView;
  if (has) {
    const a = toPct(sel.a), b = toPct(sel.b);
    Object.assign($('sel').style, { left: a + '%', width: Math.max(0, b - a) + '%' });
    Object.assign($('dimL').style, { left: '0', width: Math.max(0, Math.min(100, a)) + '%' });
    Object.assign($('dimR').style, { left: Math.min(100, Math.max(0, b)) + '%', right: '0' });
    $('hIn').style.setProperty('--at', a + '%');
    $('hOut').style.setProperty('--at', b + '%');
  }
  $('startmark').hidden = !lone || sel.a < view.a || sel.a > view.b;
  if (lone) $('startmark').style.left = toPct(sel.a) + '%';
}

on(LAYOUT, tiles);
on(LAYOUT + ' timeline clips', marks);
on('*', overlay);

// ---------- mouse ----------
let drag = null;  // { which: 'seek' | 'a' | 'b', off }
strip.addEventListener('pointerdown', e => {
  if (!s.dur || e.button !== 0) return;
  strip.setPointerCapture(e.pointerId);
  const which = e.target === $('hIn') ? 'a' : e.target === $('hOut') ? 'b' : null;
  if (which) { pushSel(); drag = { which, off: timeAt(e.clientX) - s.sel[which] }; }  // the edge stays under the grip
  else { drag = { which: 'seek' }; move(e); }
});
strip.addEventListener('pointermove', e => { if (drag) move(e); peekAt(e.clientX); });
const endDrag = () => { drag = null; };
strip.addEventListener('pointerup', endDrag);
strip.addEventListener('pointercancel', endDrag);
strip.addEventListener('pointerleave', hidePeek);
function move(e) {
  const t = timeAt(e.clientX), sel = s.sel;
  if (drag.which === 'seek') return seek(t);
  sel[drag.which] = Math.min(s.dur, Math.max(0, t - drag.off));
  if (sel.a > sel.b) { [sel.a, sel.b] = [sel.b, sel.a]; drag = { which: drag.which === 'a' ? 'b' : 'a', off: 0 }; }
  emit('sel');
  seek(sel[drag.which]);
}

// playing past the right edge of a zoomed strip turns the page
v.addEventListener('timeupdate', () => {
  if (!v.paused && !drag && v.currentTime > s.view.b && s.view.b < s.dur - 0.5) setView(v.currentTime - span() * .1, v.currentTime + span() * .9);
});

export function wheelZoom(e) {
  if (!s.dur) return;
  e.preventDefault();
  const scale = e.deltaMode ? 40 : 1;  // line-based wheels
  const horiz = e.shiftKey ? (e.deltaY || e.deltaX) : (Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : 0);
  if (horiz) {
    const dt = horiz * scale / strip.clientWidth * span();
    setView(s.view.a + dt, s.view.b + dt);
  } else {
    const t = timeAt(e.clientX), f = Math.exp(e.deltaY * scale * 0.004);  // a notch is a third in or out
    const w = Math.min(s.dur, Math.max(5, span() * f)), frac = (t - s.view.a) / span();
    setView(t - frac * w, t - frac * w + w);
  }
  peekAt(e.clientX);
}
strip.addEventListener('wheel', wheelZoom, { passive: false });

// hover preview: the frame under the mouse, without clicking. tip replaces the name of the moment there.
export function peekAt(clientX, tip) {
  if (!s.info || !s.dur) return;
  const t = timeAt(clientX), k = pieceAt(t);
  if (k < 0) return;
  const r = strip.getBoundingClientRect(), p = $('peek'), img = $('peekImg'), url = thumbUrl(k);
  if (img.dataset.u !== url) { img.dataset.u = url; img.src = url; }
  const near = tip === undefined && eventNear(s.events, t, width() / span());
  tip = tip ?? (near ? evText(near) : '');
  $('peekTime').textContent = clockAt(t) + (tip ? ' · ' + tip : '');
  p.style.left = Math.min(window.innerWidth - 330, Math.max(8, clientX - 160)) + 'px';
  p.style.top = Math.max(8, r.top - 18 - 192) + 'px';
  p.hidden = false;
  $('hoverline').hidden = false; $('hoverline').style.left = toPct(t) + '%';
}
export function hidePeek() { $('peek').hidden = true; $('hoverline').hidden = true; }
