// Everything the page knows, in one object. A module that changes it says what changed with emit(),
// and the modules that draw that thing redraw. Nothing that draws calls another module to make it redraw.
//
// Topics:
//   list      the sessions and clips from the server
//   clips     the exported clips changed (while a part is open)
//   part      another part was opened, or the open one finished loading
//   info      the open part's pieces were refreshed (it is still recording)
//   dur       its known length changed
//   view      the strip's window moved
//   sel       the clip being cut changed
//   time      the playhead moved, or play/pause
//   timeline  the game's lanes and moments arrived
//   kinds     the kinds of moments picked for the list
//   busy      an export started or ended
//   goto      a moment was jumped to
//   resize    the window changed size

import { fmtShort, pad } from './format.js';

export const s = {
  list: { sessions: [], clips: [], projects: [], live: '' },
  games: null,                 // /api/games, once: every game's title and tables, by id
  game: null,                  // the open part's game, as events.js tablesOf makes it ready to draw from
  cur: null,
  info: null,                  // /api/part for it: url, first, starts[], duration, live, offset, t0
  dur: 0,                      // its known length (grows while it records)
  view: { a: 0, b: 0 },        // the window of the strip
  sel: { a: null, b: null },   // the clip being cut
  selUndo: [], selRedo: [],
  tl: null,                    // /api/timeline for it: the game's lanes in order (a heat lane also gets busy and norm)
  events: [],                  // its moments and your tags, by time: { t, kind, text?, multi? }
  shown: [],                   // the events it lists; N walks these
  cue: null,
  route: { page: 'library' },
  lastSaved: null,
  exportMode: 'exact',
  pendingPreview: null,
  exporting: '',               // what the export is doing, while there is one
  keeping: '',                 // what keeping a range is doing, while there is one
  removing: false,
  syncing: false,
};

// topics that move things along the strip
export const LAYOUT = 'part info dur view resize';

const subs = [];
export function on(topics, fn) { subs.push([topics === '*' ? null : topics.split(' '), fn]); }
export function emit(...topics) {
  for (const [want, fn] of subs) if (!want || want.some(t => topics.includes(t))) fn();
}
on('route part sel mode', () => { s.pendingPreview = null; });

export const span = () => Math.max(0.001, s.view.b - s.view.a);
export const toPct = t => (t - s.view.a) / span() * 100;
export const isZoomed = () => !!s.dur && (s.view.a > 0.01 || s.view.b < s.dur - 0.5);
export const hasClip = () => s.sel.a != null && s.sel.b != null;
export const isImported = () => !!s.cur?.imported;
export const isBusy = () => !!(s.exporting || s.keeping || s.removing || s.syncing);

// wall-clock time of a moment of the open part (what the game's clock showed), or elapsed time without t0
export const clockAt = (t, sec = true) => {
  if (!s.info || !s.info.t0) return fmtShort(t);
  const d = new Date((s.info.t0 + t) * 1000);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}` + (sec ? ':' + pad(d.getSeconds()) : '');
};

// index into info.starts of the piece holding time t
export function pieceAt(t) {
  if (!s.info) return -1;
  const starts = s.info.starts; let lo = 0, hi = starts.length - 1;
  if (hi < 0) return -1;
  while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (starts[mid] <= t) lo = mid; else hi = mid - 1; }
  return lo;
}
export const thumbUrl = k => `/t/${encodeURIComponent(s.cur.name)}/${s.info.first + k}.jpg`;

// exported clips that lie in the open part
export function savedClips() {
  if (!s.cur || !s.info || !s.dur) return [];
  const out = [];
  for (const c of s.list.clips) {
    if (c.session !== s.cur.name) continue;
    let a;
    if (c.session_time != null) a = c.session_time - (s.info.offset || 0);
    else if ((c.part || 0) === s.cur.part) a = c.start;
    else continue;
    const b = a + (c.end - c.start);
    if (b > 0 && a < s.dur) out.push({ a, b, name: c.file.replace(/^\d{4}-\d\d-\d\d_/, '').replace(/\.mp4$/, '') });
  }
  return out;
}

export function setDur(d) {
  if (!d || !isFinite(d) || Math.abs(d - s.dur) < 0.01) return;
  const atEnd = s.view.b >= s.dur - 0.5, full = s.view.a < 0.01 && atEnd, grow = d - s.dur;
  s.dur = d;
  if (full) s.view.b = d;
  else if (atEnd && grow > 0) { s.view.a += grow; s.view.b += grow; }  // zoomed in on the live end: follow it
  emit('dur', 'view');
}

export function setView(a, b) {
  if (!s.dur) return;
  const w = Math.min(s.dur, Math.max(5, b - a));
  a = Math.min(Math.max(0, a), Math.max(0, s.dur - w));
  s.view = { a, b: a + w };
  emit('view');
}

export function pushSel() {
  s.selUndo.push({ ...s.sel });
  if (s.selUndo.length > 50) s.selUndo.shift();
  s.selRedo.length = 0;
}
export function setSel(a, b) {
  if (a === s.sel.a && b === s.sel.b) return;
  pushSel(); s.sel = { a, b }; emit('sel');
}
// false when there is nothing to undo (or redo)
export function undoSel(redo) {
  const from = redo ? s.selRedo : s.selUndo, to = redo ? s.selUndo : s.selRedo;
  if (!from.length) return false;
  to.push({ ...s.sel }); s.sel = from.pop(); emit('sel');
  return true;
}
