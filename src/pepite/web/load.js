// From the server into the state: the games' tables once, the session list every few seconds, the part you
// open, and its pieces and timeline again while it is still recording.

import * as api from './api.js';
import { $ } from './dom.js';
import { tablesOf } from './events.js';
import * as hash from './hash.js';
import { load, message, unload } from './player.js';
import { s, emit, isCur, setDur } from './state.js';

let booted = false, clipSig = '';

export async function refreshList() {
  try { [s.games, s.list] = await Promise.all([s.games || api.getGames(), api.getState()]); } catch (e) { return; }
  emit('list');
  if (!booted && s.list.sessions.length) { booted = true; boot(); }
  const sig = JSON.stringify(s.list.clips.map(c => [c.file, c.start, c.end]));
  if (sig !== clipSig) { clipSig = sig; if (s.cur && s.dur) emit('clips'); }
  // keep the open part's piece list current while it records (and notice when a split closes it)
  if (s.cur && s.info && s.info.live) refreshInfo();
}

function boot() {
  const h = hash.read(), { sessions, live } = s.list;
  if (h && sessions.some(x => x.name === h.name)) return openPart(h.name, h.part, { restore: h.restore });
  const recording = sessions.find(x => x.name === live)?.parts.find(p => p.live);
  if (recording) return openPart(live, recording.part, { focusName: true });

  const playable = x => x.game.id === 'wow' && x.duration > 0;
  const recent = sessions.find(x => !x.kept && playable(x)) || sessions.find(playable);
  if (recent) openPart(recent.name, recent.parts.findLast(p => p.duration > 0).part);
  else message('Choose a session to start clipping.');
}

export async function openPart(name, part, opt = {}) {
  if (isCur(name, part)) { s.side = 'moments'; return emit('side'); }  // already open: only bring its moments back
  unload(); message('Loading…');
  const x = s.list.sessions.find(x => x.name === name);
  Object.assign(s, { cur: { name, part }, game: tablesOf(x ? x.game.id : ''), side: 'moments', info: null, dur: 0,
    tl: null, events: [], shown: [], sel: { a: null, b: null }, view: { a: 0, b: 0 } });
  s.selUndo.length = s.selRedo.length = 0;
  emit('part', 'side');
  let info;
  try { info = await api.getPart(name, part); }
  catch (e) {
    if (isCur(name, part)) { s.cur = null; s.side = 'sessions'; emit('part', 'side'); message(e.message); }
    return;
  }
  if (!isCur(name, part)) return;
  const dur = info.duration || 0, clamp = t => Math.min(dur, Math.max(0, t));
  let view = { a: 0, b: dur }, sel = s.sel, startAt = 0;
  if (opt.restore) {
    const r = opt.restore;
    if (r.v && r.v[1] > r.v[0]) view = { a: clamp(r.v[0]), b: clamp(r.v[1]) };
    if (view.b - view.a < 5) view = { a: 0, b: dur };
    if (r.c && r.c[0] != null) sel = { a: clamp(r.c[0]), b: r.c[1] != null && r.c[1] > r.c[0] ? (info.live ? r.c[1] : clamp(r.c[1])) : null };
    startAt = clamp(r.t);
  } else if (info.live) {
    // opened while the game records, most often right after a play: the last 30 s up to now are the clip.
    // "now" can be a few seconds past what is on disk; the export waits for the recorder to catch up.
    const now = info.t0 ? Date.now() / 1000 - info.t0 : dur, b = Math.max(dur, Math.min(now, dur + 8));
    sel = { a: Math.max(0, b - 30), b };
    view = { a: Math.max(0, dur - 120), b: dur };
    startAt = Math.max(0, Math.min(sel.a, dur - 1));
  }
  Object.assign(s, { info, dur, view, sel });
  emit('part');
  loadTimeline();
  load(info.url, startAt);
  if (opt.focusName) $('label').focus();
}

export async function refreshInfo() {
  const want = s.cur;
  try {
    const info = await api.getPart(want.name, want.part);
    if (!isCur(want.name, want.part)) return;
    s.info = info; setDur(info.duration); emit('info');
  } catch (e) {}
  loadTimeline();
}

async function loadTimeline() {
  const want = s.cur;
  try {
    const tl = await api.getTimeline(want.name, want.part);
    if (!isCur(want.name, want.part)) return;
    const game = tablesOf(tl.game);
    // a heat lane's scale: 98th percentile of the busy seconds, so one huge spike doesn't flatten the rest
    const p98 = a => { const x = a.filter(x => x > 0).sort((x, y) => x - y); return x[Math.floor(x.length * .98)] || 1; };
    for (const l of tl.lanes) {
      if (game.lanes.get(l.id).type !== 'heat') continue;
      l.busy = l.up.some(x => x > 0) || l.down.some(x => x > 0);
      l.norm = { up: p98(l.up), down: p98(l.down) };
    }
    Object.assign(s, { game, tl, events: [...tl.moments, ...tl.tags.map(t => ({ t, kind: 'tag' }))].sort((a, b) => a.t - b.t) });
    emit('timeline');
  } catch (e) {}
}
