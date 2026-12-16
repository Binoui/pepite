// The sidebar's second view: the moments of the open part, the chips that pick which kinds are listed,
// and the row the playhead is on.

import { clipMoment, gotoMoment, zoomToSpan } from './actions.js';
import { $ } from './dom.js';
import { currentMoment, dot, evText } from './events.js';
import { esc, fmt, fmtLen, plural } from './format.js';
import { v } from './player.js';
import { s, clockAt, emit, isImported, on, pieceAt, savedClips, thumbUrl } from './state.js';

const BLANK = 'data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==';

const picksByGame = new Map();
// 'clipdesk' is the name before the rename, read so earlier picks survive it
const pickKey = (id, name = 'pepite') => id === 'wow' ? name + '.kinds' : name + '.kinds.' + id;

function picks() {
  const { id, picked } = s.game;
  if (!picksByGame.has(id)) {
    let saved;
    try { saved = JSON.parse(localStorage.getItem(pickKey(id)) || localStorage.getItem(pickKey(id, 'clipdesk'))); } catch (e) {}
    picksByGame.set(id, Array.isArray(saved) ? saved : picked);
  }
  return picksByGame.get(id);
}

function chips() {
  const box = $('chips'), picked = picks();
  box.innerHTML = '';
  box.hidden = !s.events.length;
  if (box.hidden) return;
  for (const k of s.game.chips) {
    const n = s.events.filter(e => e.kind === k.id).length, b = document.createElement('button');
    b.className = 'chip'; b.type = 'button'; b.dataset.key = 'chip:' + k.id; b.disabled = !n;
    b.setAttribute('aria-pressed', picked.includes(k.id));
    b.innerHTML = `${dot(k)}${esc(k.chip.label)}<span class="n">${n}</span>`;
    b.onclick = () => {
      const p = picks();
      const next = p.includes(k.id) ? p.filter(x => x !== k.id) : [...p, k.id];
      picksByGame.set(s.game.id, next);
      try { localStorage.setItem(pickKey(s.game.id), JSON.stringify(next)); } catch (e) {}
      emit('kinds');
    };
    box.appendChild(b);
  }
}

// thumbnails load as their rows scroll into sight
const thumbs = new IntersectionObserver(es => {
  for (const x of es) if (x.isIntersecting) { x.target.src = x.target.dataset.src; thumbs.unobserve(x.target); }
}, { root: $('moments'), rootMargin: '300px' });

function nothingListed() {
  if (!s.events.length) {
    return `<div class="empty">${s.game.id === 'wow'
      ? 'No combat moments here. Use I and O to mark a clip. To see combat events next time, type /combatlog in WoW.'
      : `No moments logged for ${esc(s.game.title)}. Scrub the strip or tag plays with Alt+F12 in game.`}</div>`;
  }
  const p = picks(), count = k => s.events.filter(e => e.kind === k.id).length;
  const other = s.game.chips.filter(k => !p.includes(k.id)).map(k => [k, count(k)]).filter(x => x[1]);
  const picked = s.game.chips.filter(k => p.includes(k.id)).map(k => k.chip.many);
  return `<div class="empty">${picked.length ? `No ${esc(picked.join(', ').replace(/, ([^,]*)$/, ' or $1'))} in this recording.` : 'No kind is picked.'} ` +
    (other.length ? `It has ${esc(other.map(([k, n]) => plural(n, k.chip.one, k.chip.many)).join(', '))}: turn them on above.`
      : 'Scrub the strip or tag plays with Alt+F12 in game.') + '</div>';
}

let drawn = '', current = -2;
function list() {
  const box = $('moments'), saved = savedClips(), picked = picks();
  const isSaved = e => saved.some(b => b.a - 1 <= e.t && e.t <= b.b + 1);
  s.shown = s.events.filter(e => picked.includes(e.kind) && e.t <= s.dur + 1);
  $('momentHint').hidden = !s.shown.length;
  const sig = JSON.stringify([s.cur, s.info?.sync?.revision, s.shown.map(e => [e.t, e.kind, e.text, isSaved(e)])]);
  if (s.shown.length && sig === drawn) return;
  drawn = sig;
  const focused = box.contains(document.activeElement) && document.activeElement.dataset.key;
  thumbs.disconnect();
  box.innerHTML = '';
  current = -2;
  if (isImported() && !s.info?.sync) {
    box.innerHTML = `<div class="empty syncHint">To add WoW moments, pause on a kill and choose Sync WoW log.</div>
      <div class="empty">To trim manually, press <kbd>I</kbd> at the start of your clip and <kbd>O</kbd> at the end.
      Press <kbd>P</kbd> to preview, then choose Export clip.</div>`;
    return;
  }
  if (!s.tl) { box.innerHTML = `<div class="empty">Reading the ${esc(s.game.title)} log…</div>`; return; }
  if (!s.shown.length) { box.innerHTML = nothingListed(); return; }
  // the places lane's spans head the list, never one drawn over them; a game without one has no headings
  const places = s.game.places, spans = places && s.tl.lanes.find(l => l.id === places.id).spans;
  let last;
  s.shown.forEach((e, i) => {
    const place = spans && (spans.find(x => !places.kinds[x.kind].over && x.a <= e.t && e.t <= x.b) || null);
    if (spans && place !== last) {  // a heading for each stretch in one place
      last = place;
      const g = document.createElement('button');
      g.className = 'mgroup'; g.type = 'button'; g.dataset.key = 'g:' + (place ? place.a : 'none') + ':' + i;
      g.innerHTML = place ? `<span class="t">${esc(place.label)}</span><span class="m">${clockAt(place.a, false)} · ${fmtLen(place.b - place.a)}</span>`
        : `<span class="t">${esc(places.between)}</span>`;
      if (place) { g.title = 'Zoom the strip to this stretch'; g.onclick = () => zoomToSpan(place); } else g.disabled = true;
      box.appendChild(g);
    }
    const wrap = document.createElement('div');
    wrap.className = 'mitem';
    const r = document.createElement('button'), k = pieceAt(e.t), label = evText(e, true);
    const at = s.info?.sync ? fmt(e.t) : clockAt(e.t);
    r.className = 'mrow'; r.type = 'button'; r.dataset.i = i; r.dataset.key = `m:${e.kind}:${e.t}`;
    r.innerHTML = `<img alt="" src="${BLANK}"><span>` +
      `<span class="mt">${at}</span><span class="mx">${dot(s.game.kinds.get(e.kind), e.multi)}${esc(label)}</span>` +
      (isSaved(e) ? '<span class="ms">Already a clip</span>' : '') + '</span>';
    r.onclick = () => gotoMoment(e);
    if (k >= 0) { const im = r.firstChild; im.dataset.src = thumbUrl(k); thumbs.observe(im); }
    const c = document.createElement('button');
    c.className = 'b mclip'; c.type = 'button'; c.dataset.key = `clip:${e.kind}:${e.t}`;
    c.textContent = 'Clip';
    c.setAttribute('aria-label', `Clip ${label} at ${at}`);
    c.onclick = () => clipMoment(e);
    wrap.append(r, c);
    box.appendChild(wrap);
  });
  markCurrent();
  if (focused) box.querySelector(`[data-key="${CSS.escape(focused)}"]`)?.focus();
}

function markCurrent(scroll) {
  const idx = currentMoment(v.currentTime || 0);
  if (idx === current && !scroll) return;
  current = idx;
  const box = $('moments');
  for (const r of box.querySelectorAll('.mrow.now')) { r.classList.remove('now'); r.removeAttribute('aria-current'); }
  const row = idx >= 0 && box.querySelector(`.mrow[data-i="${idx}"]`);
  if (row) { row.classList.add('now'); row.setAttribute('aria-current', 'true'); if (scroll) row.scrollIntoView({ block: 'nearest' }); }
}

on('part timeline kinds', chips);
on('part timeline kinds clips', list);
on('*', () => markCurrent());
on('goto', () => markCurrent(true));
