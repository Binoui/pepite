// From the server into the state: the games' tables once, the session list every few seconds, the part you
// open, and its pieces and timeline again while it is still recording.

import * as api from './api.js';
import { leaveStudio } from './studio.js';
import { $, caption, toast } from './dom.js';
import { tablesOf } from './events.js';
import * as hash from './hash.js';
import { load, message, unload } from './player.js';
import { s, emit, isImported, setDur } from './state.js';

let booted = false, clipSig = '', request = 0, applied = 0, pendingSync;

export async function refreshList() {
  const turn = ++request;
  try {
    const [games, list] = await Promise.all([s.games || api.getGames(), api.getState()]);
    if (turn < applied) return;
    applied = turn;
    Object.assign(s, { games, list });
  } catch (e) { if (!booted) toast(e.message, true); return; }
  if (!booted) {
    booted = true;
    window.addEventListener('hashchange', navigate);
    navigate();
  }
  emit('list');
  const sig = JSON.stringify(s.list.clips.map(c => [c.file, c.start, c.end]));
  if (sig !== clipSig) { clipSig = sig; if (s.cur && s.dur) emit('clips'); }
  if (s.info?.live) refreshInfo();
  if (isImported() && s.info && !s.syncing && !pendingSync) {
    const x = s.list.sessions.find(x => x.name === s.cur.name);
    if (x && syncChanged(x, s.info)) await refreshSync();
    else if (x && !s.tl) await loadTimeline();
  }
}

const syncChanged = (a, b) => a.sync?.revision !== b.sync?.revision || a.sync_error !== b.sync_error;

async function navigate() {
  const hashBeforeSave = location.hash;
  if (s.route.page === 'studio' && !await leaveStudio()) {
    history.replaceState(null, '', '#studio=' + s.route.id);
    return;
  }
  if (location.hash !== hashBeforeSave) return;
  const { sessions, live, projects = [] } = s.list;
  const h = hash.read(), id = new URLSearchParams(location.hash.slice(1)).get('studio');
  if (s.cur) {
    caption('');
    unload();
    pendingSync = null;
    Object.assign(s, { cur: null, info: null, tl: null, dur: 0, lastSaved: null });
    $('help').hidden = $('peek').hidden = true;
    $('helpBtn').setAttribute('aria-expanded', 'false');
    $('label').value = $('note').value = '';
  }
  const quick = location.hash === '#quick';
  let target = h;
  if (quick) {
    const playable = sessions.filter(x => x.duration > 0);
    const x = sessions.find(x => x.name === live) || playable.find(x => !x.kept) || playable[0];
    const p = x?.parts.findLast(p => p.live || p.duration > 0);
    if (p) target = { name: x.name, part: p.part, quick: true };
  }
  if (target && sessions.some(x => x.name === target.name && x.parts.some(p => p.part === target.part))) {
    s.route = { page: 'clipper' };
  } else if (id && projects.some(p => p.id === id)) {
    s.route = { page: 'studio', id };
  } else {
    s.route = { page: 'library' };
    if (id || target || quick) {
      history.replaceState(null, '', location.pathname);
      if (!quick || sessions.length) {
        toast(id ? 'Project unavailable.' : quick ? 'No recording to clip yet.' : 'Recording unavailable.', true);
      }
    }
  }
  $('viewSessions').hidden = s.route.page !== 'library';
  $('viewMoments').hidden = $('clipper').hidden = s.route.page !== 'clipper';
  $('studio').hidden = s.route.page !== 'studio';
  document.title = (s.route.page === 'library' ? 'Library' : s.route.page === 'studio' ? 'Studio' : 'Clipper') + ' · Pépite';
  emit('route');
  if (s.route.page === 'clipper') openPart(target);
}

async function openPart({ name, part, restore, quick, sync }) {
  message('Loading…');
  const x = s.list.sessions.find(x => x.name === name);
  const cur = { name, part, imported: x.imported };
  Object.assign(s, { cur, game: tablesOf(x.game.id), info: null, dur: 0,
    tl: null, events: [], shown: [], sel: { a: null, b: null }, view: { a: 0, b: 0 } });
  s.selUndo.length = s.selRedo.length = 0;
  emit('part');
  let info;
  try { info = await api.getPart(name, part); }
  catch (e) {
    if (s.cur === cur) { toast(e.message, true); location.hash = ''; }
    return;
  }
  if (s.cur !== cur) return;
  if (sync && sync !== info.sync?.revision) {
    toast('The recording sync changed. Find the play again.', true);
    location.hash = 'library';
    refreshList();
    return;
  }
  const dur = info.duration || 0, clamp = t => Math.min(dur, Math.max(0, t));
  let view = { a: 0, b: dur }, sel = s.sel, startAt = 0;
  if (restore) {
    const r = restore;
    if (r.v && r.v[1] > r.v[0]) view = { a: clamp(r.v[0]), b: clamp(r.v[1]) };
    if (view.b - view.a < 5) view = { a: 0, b: dur };
    if (r.c && r.c[0] != null) sel = { a: clamp(r.c[0]), b: r.c[1] != null && r.c[1] > r.c[0] ? (info.live ? r.c[1] : clamp(r.c[1])) : null };
    startAt = clamp(r.t);
  } else if (info.live || quick) {
    // opened while the game records, most often right after a play: the last 30 s up to now are the clip.
    // "now" can be a few seconds past what is on disk; the export waits for the recorder to catch up.
    const now = info.live && info.t0 ? Date.now() / 1000 - info.t0 : dur, b = Math.max(dur, Math.min(now, dur + 8));
    sel = { a: Math.max(0, b - 30), b };
    view = { a: Math.max(0, dur - 120), b: dur };
    startAt = Math.max(0, Math.min(sel.a, dur - 1));
  }
  Object.assign(s, { info, dur, view, sel });
  emit('part');
  loadTimeline();
  load(info.url, startAt);
  if (quick) $('label').focus();
}

export async function refreshInfo() {
  const want = s.cur;
  try {
    const info = await api.getPart(want.name, want.part);
    if (s.cur !== want) return;
    s.info = info; setDur(info.duration); emit('info');
  } catch (e) {}
  loadTimeline();
}

export async function refreshSync() {
  const want = s.cur, pending = api.getPart(want.name, want.part);
  pendingSync = pending;
  try {
    const info = await pending;
    if (s.cur !== want || pendingSync !== pending) return;
    if (syncChanged(info, s.info)) {
      caption('');
      Object.assign(s, { info, tl: null, events: [], cue: null });
      emit('info', 'timeline');
    }
    await loadTimeline();
  } catch (e) {
    if (s.cur === want && pendingSync === pending) toast(e.message, true);
  } finally { if (pendingSync === pending) pendingSync = null; }
}

async function loadTimeline() {
  const want = s.cur, info = s.info;
  try {
    const tl = await api.getTimeline(want.name, want.part);
    if (s.cur !== want || (want.imported && s.info !== info)) return;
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
