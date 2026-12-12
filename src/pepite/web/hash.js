// The open part, playhead, zoom and clip live in the address, so a reload comes back to them.

import { v } from './player.js';
import { s, on, isZoomed } from './state.js';

let timer;
function save() {
  clearTimeout(timer);
  const current = location.hash;
  timer = setTimeout(() => {
    if (s.route.page !== 'clipper' || !s.cur || !s.info || location.hash !== current) return;
    const p = new URLSearchParams({ s: s.cur.name, p: s.cur.part, t: (v.currentTime || 0).toFixed(2) });
    if (isZoomed()) p.set('v', `${s.view.a.toFixed(1)}-${s.view.b.toFixed(1)}`);
    if (s.sel.a != null) p.set('c', `${s.sel.a.toFixed(3)}-${s.sel.b != null ? s.sel.b.toFixed(3) : ''}`);
    history.replaceState(null, '', '#' + p);
  }, 300);
}
on('*', save);

// what the address asks for: { name, part, restore: { t, v: [a, b] | null, c: [a, b | null] | null } }
export function read() {
  const h = new URLSearchParams(location.hash.slice(1)), name = h.get('s');
  if (!name) return null;
  const pair = k => (h.get(k) || '').split('-').map(x => x === '' ? null : +x);
  return { name, part: +h.get('p') || 0,
    restore: !h.has('t') && !h.has('v') && !h.has('c') ? null : { t: +h.get('t') || 0, v: h.get('v') ? pair('v') : null, c: h.get('c') ? pair('c') : null } };
}
