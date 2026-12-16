// The rows under the strip: time, buttons and the clip's range, then the keyboard, then the shortcuts panel.

import * as act from './actions.js';
import { $, toast } from './dom.js';
import { dot, tablesOf } from './events.js';
import { esc, fmt, fmtClip, fmtSpan } from './format.js';
import { seek, togglePlay, v } from './player.js';
import { s, clockAt, emit, hasClip, isBusy, isImported, isZoomed, on, span } from './state.js';

function draw() {
  const ct = v.currentTime || 0, { dur, sel } = s, has = hasClip(), lone = sel.a != null && sel.b == null;
  $('timeNow').textContent = dur ? clockAt(ct) : '–';
  $('timeEl').textContent = dur ? `${fmt(ct, 2)} / ${fmt(dur)}` : '';
  const r = $('range');
  r.classList.toggle('has', has);
  if (!dur) r.textContent = '';
  else if (has) r.innerHTML = `${clockAt(sel.a)} → ${clockAt(sel.b)} · <b>${fmtClip(sel.b - sel.a)}</b>`;
  else if (lone) r.textContent = `Start ${clockAt(sel.a)} · set end (O)`;
  else r.textContent = s.shown.length ? 'Choose Clip or set a start and end' : 'Set a start (I) and an end (O)';
  $('clearSel').hidden = sel.a == null;
  for (const id of ['play', 'setIn', 'setOut', 'last30', 'zoom']) $(id).disabled = !dur;
  $('playSel').disabled = !has || !!s.pendingPreview;
  $('previewLabel').textContent = s.pendingPreview ? 'Checking…' : 'Preview clip';
  const busy = isBusy();
  $('clearSel').disabled = busy;
  $('export').disabled = !has || busy;
  $('exportLabel').textContent = s.exporting || 'Export clip';
  $('keep').disabled = !has || busy;
  $('keepLabel').textContent = s.keeping || 'Keep';
  $('removeImport').disabled = busy;
  $('clipTag').hidden = !s.events.some(e => e.kind === 'tag');
  $('playLabel').textContent = v.paused ? 'Play' : 'Pause';
  $('now').hidden = !(s.info && s.info.live);
  const zoomed = isZoomed();
  const whole = s.cur && (s.list.sessions.find(x => x.name === s.cur.name) || { parts: [] }).parts.length > 1 ? 'part' : 'session';
  $('zoomhint').textContent = !dur ? '' : zoomed ? `${fmtSpan(span())} shown` : `Whole ${whole} · scroll to zoom`;
  $('showAll').hidden = !zoomed;
}
on('*', draw);
on('part mode', () => {
  const fast = s.exportMode === 'fast';
  $('exactCut').setAttribute('aria-pressed', !fast);
  $('fastCopy').setAttribute('aria-pressed', fast);
  $('modeHint').textContent = fast
    ? 'Original quality. May include footage before and after the marks. Press P to preview.'
    : 'Re-encodes only the selected frames. Takes longer.';
});
on('list part', () => {
  $('editor').hidden = !s.cur;
  $('keep').hidden = $('keepKey').hidden = $('keepHelp').hidden = isImported();
});

$('play').onclick = togglePlay;
$('setIn').onclick = act.setIn; $('setOut').onclick = act.setOut; $('last30').onclick = act.last30;
$('playSel').onclick = act.playSel; $('clipTag').onclick = act.clipTag; $('clearSel').onclick = act.clearSel;
$('keep').onclick = act.keepRange; $('export').onclick = act.exportClip;
$('exactCut').onclick = () => { s.exportMode = 'exact'; emit('mode'); };
$('fastCopy').onclick = () => { s.exportMode = 'fast'; emit('mode'); };
$('unkeep').onclick = act.unkeepCur;
$('removeImport').onclick = act.removeImport;
$('zoom').onclick = act.zoomIn; $('showAll').onclick = act.showAll; $('now').onclick = act.jumpNow;
$('split').onclick = act.splitNow; $('tagNow').onclick = act.tagNow;
// a control clicked with the mouse gives the keyboard back, so Space keeps meaning play
document.addEventListener('click', e => { const b = e.target.closest('button, a.item'); if (b && e.detail > 0) b.blur(); });

let legendOf = null;
function helpText() {
  const g = s.game || tablesOf('wow');
  $('nowHelp').textContent = `jump to now, while ${g.title} is recording`;
  if (g === legendOf) return;
  legendOf = g;
  const row = (d, label) => `<span>${d}${esc(label)}</span>`;
  const series = [...g.lanes.values()].filter(l => l.type === 'heat').flatMap(l => [l.up, l.down]);
  $('legend').innerHTML = g.legend.map(k => row(dot(k), k.legend) + (k.multi ? row(dot(k, true), k.multi) : '')).join('') +
    series.map(x => row(`<i class="dot series" style="--c:${esc(x.color)}"></i>`, x.legend)).join('') +
    row('<i class="dot saved"></i>', 'Already exported as a clip');
}
on('list part timeline', helpText);

function toggleHelp(open) {
  const h = $('help');
  open = open ?? h.hidden;
  h.hidden = !open; $('helpBtn').setAttribute('aria-expanded', open);
}
$('helpBtn').onclick = () => toggleHelp();
document.addEventListener('pointerdown', e => { if (!$('help').hidden && !e.target.closest('#help, #helpBtn')) toggleHelp(false); });

document.addEventListener('keydown', e => {
  if (s.route.page !== 'clipper') return;
  const el = e.target, k = (e.key || '').toLowerCase();
  if (el.tagName === 'SELECT' || el.type === 'file') return;
  if (el.tagName === 'INPUT') {  // typing: Enter saves the clip, Esc gives the keys back
    if (e.key === 'Enter') { e.preventDefault(); act.exportClip(); }
    else if (e.key === 'Escape') el.blur();
    return;
  }
  if (e.ctrlKey || e.metaKey) {  // browser shortcuts stay the browser's, except undo for the clip
    if (k === 'z' && !e.altKey && s.dur) { e.preventDefault(); act.undo(e.shiftKey); }
    return;
  }
  if (e.altKey) return;
  // a button or link reached with Tab keeps Space and Enter for itself
  if ((e.key === ' ' || e.key === 'Enter') && el.closest && el.closest('button, a') && el.matches(':focus-visible')) return;
  if (e.key === '?') { e.preventDefault(); return toggleHelp(); }
  if (e.key === 'Escape') { if (!$('help').hidden) toggleHelp(false); else act.clearSel(); return; }
  if (!s.dur) return;
  const step = d => { e.preventDefault(); seek(v.currentTime + d); };
  if (e.key === ' ') { e.preventDefault(); togglePlay(); }
  else if (e.key === 'Enter') { e.preventDefault(); if (hasClip()) $('label').focus(); else toast('Set a start (I) and an end (O) first.', true); }
  else if (e.key === 'ArrowLeft') step(-1);
  else if (e.key === 'ArrowRight') step(1);
  else if (k === 'j') step(e.shiftKey ? -60 : -10);
  else if (k === 'l') step(e.shiftKey ? 60 : 10);
  else if (e.key === ',') { v.pause(); step(-1 / 60); }
  else if (e.key === '.' || e.key === ';') { v.pause(); step(1 / 60); }
  else if (k === 'i') act.setIn();
  else if (k === 'o') act.setOut();
  else if (k === 'b') act.last30();
  else if (k === 'p') act.playSel();
  else if (k === 'k') act.keepRange();
  else if (k === 'z') e.shiftKey ? act.showAll() : act.zoomIn();
  else if (k === 'r') act.jumpNow();
  else if (k === 't') act.clipTag();
  else if (k === 'n') { e.preventDefault(); act.jumpMoment(e.shiftKey ? -1 : 1); }
});
