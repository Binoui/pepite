// Everything a key, a button or a click on a mark can do.

import * as api from './api.js';
import { $, caption, toast } from './dom.js';
import { currentMoment, evText, leadOf } from './events.js';
import { fmtSpan } from './format.js';
import { refreshInfo, refreshList } from './load.js';
import { playFrom, playSpan, seek, v } from './player.js';
import { s, clockAt, emit, hasClip, isBusy, isImported, pushSel, setSel, setView, span, undoSel } from './state.js';

// ---------- the clip ----------
export function setIn() {
  const t = v.currentTime;
  let b = s.sel.b;
  if (b != null && b <= t) b = t + (b - s.sel.a) <= s.dur ? t + (b - s.sel.a) : null;  // past the end: the clip moves here, same length
  setSel(t, b);
}
export function setOut() {
  const t = v.currentTime;
  if (t < 0.05) return toast('Move the playhead to where the clip should end first.');
  setSel(s.sel.a == null || s.sel.a >= t ? Math.max(0, t - 30) : s.sel.a, t);
}
export function last30() {
  const t = v.currentTime;
  if (t < 0.05) return toast('Move the playhead to the end of the play first.');
  setSel(Math.max(0, t - 30), t);
}
export function clearSel() { if (s.sel.a != null) setSel(null, null); }
export function undo(redo) {
  if (!undoSel(redo)) toast(redo ? 'Nothing to redo.' : 'No earlier clip to bring back.');
}

function selectedClip() {
  return { name: s.cur.name, part: s.cur.part, start: s.sel.a, end: s.sel.b, mode: s.exportMode };
}

export async function playSel() {
  if (!s.cur || !hasClip() || s.pendingPreview) return;
  const clip = selectedClip();
  if (clip.mode === 'exact') return playSpan(clip.start, Math.min(clip.end, s.dur));
  s.pendingPreview = clip;
  emit('preview');
  try {
    const bounds = await api.previewExport(clip);
    if (s.pendingPreview === clip) playSpan(bounds.start, bounds.end);
  } catch (e) {
    if (s.pendingPreview === clip) toast(`Could not preview Fast copy. ${e.message} Try Exact cut.`, true);
  } finally {
    if (s.pendingPreview === clip) { s.pendingPreview = null; emit('preview'); }
  }
}

function clipOf(e) {
  const [before, after] = e.kind === 'tag' ? [30, 2] : [20, 4];
  return { a: Math.max(0, e.t - before), b: Math.min(s.dur, e.t + after) };
}
export function clipMoment(e) {
  if (!s.dur || isBusy()) return;
  const { a, b } = clipOf(e), c = (a + b) / 2;
  setSel(a, b);
  setView(c - 40, c + 40);
  v.pause();
  seek(a, e);
  caption(`${clockAt(e.t)} · ${evText(e)}`);
}

// select the 30 s before the next tag (the play) plus 2 s after it
export function clipTag() {
  const isSel = e => { const c = clipOf(e); return hasClip() && Math.abs(c.a - s.sel.a) < 0.01 && Math.abs(c.b - s.sel.b) < 0.01; };
  const after = s.events.filter(e => e.kind === 'tag' && e.t > v.currentTime - 2 && e.t <= s.dur + 1);
  const e = after[after.findIndex(isSel) + 1];
  if (!e) return toast(!s.events.some(e => e.kind === 'tag') ? 'No tags here. Press Alt+F12 in game right after a play.'
    : after.length ? 'That was the last tag.' : 'No tag after this point.');
  clipMoment(e);
}

const sleep = ms => new Promise(r => setTimeout(r, ms));
const busy = text => { s.exporting = text; emit('busy'); };
const busyKeep = text => { s.keeping = text; emit('busy'); };
async function waitForLive(want, setBusy, clip) {
  // a live clip can end a few seconds past what is on disk: wait for the recorder to write them
  for (let n = 0; s.cur === want && s.info.live && s.dur < (clip?.end ?? s.sel.b) - 0.05 && n < 12; n++) {
    setBusy('Waiting for the recorder…');
    await sleep(750); if (s.cur === want) await refreshInfo();
  }
  if (s.cur !== want) throw new Error('The session changed before the clip was saved.');
  const { start, end, mode } = clip ?? { start: s.sel.a, end: s.sel.b };
  const b = Math.min(end, s.dur);
  return [mode === 'exact' ? start : Math.max(0, start - (end - b)), b];
}
export async function exportClip() {
  if (isBusy()) return;
  if (!s.cur || !hasClip()) return toast('Set a start (I) and an end (O) first.', true);
  const want = s.cur, clip = selectedClip();
  if (clip.mode === 'exact' && !s.list.exact_cut) return toast('Restart the updated Pépite service to enable Exact cut.', true);
  const label = $('label').value, note = $('note').value;
  const same = s.list.clips.find(c => c.session === clip.name && (c.part || 0) === clip.part &&
    (c.mode ?? 'fast') === clip.mode && Math.abs(c.start - clip.start) < 0.001 && Math.abs(c.end - clip.end) < 0.001);
  if (same) return toast(`Already saved as ${same.file}`);
  busy('Export clip');
  try {
    const [start, end] = await waitForLive(want, busy, clip);
    busy('Saving…');
    const r = await api.exportClip({ ...clip, start, end, label, note });
    if ((r.mode ?? 'fast') !== clip.mode) throw new Error('Unexpected export mode. Check the clip before sharing and restart Pépite.');
    if (s.cur !== want) return await refreshList();
    toast('Saved ' + r.file);
    s.lastSaved = r.file;
    emit('saved');
    if (s.sel.a === clip.start && s.sel.b === clip.end && clip.mode === s.exportMode &&
        $('label').value === label && $('note').value === note) {
      $('note').value = '';
      document.activeElement?.blur();
      clearSel();
    }
    await refreshList();
  } catch (e) { if (s.cur === want) toast(e.message, true); }
  finally { busy(''); }
}
export async function keepRange() {
  if (isImported()) return toast('Imported copies stay in the Library until you remove them.');
  if (isBusy()) return;
  if (!s.cur || !hasClip()) return toast('Set a start (I) and an end (O) first.', true);
  const want = s.cur;
  busyKeep('Keep');
  try {
    const [a, b] = await waitForLive(want, busyKeep);
    busyKeep('Keeping…');
    const r = await api.keepRange({ name: want.name, part: want.part, start: a, end: b });
    toast(`Kept ${fmtSpan(r.duration)}`);
    if ((r.mode ?? 'fast') !== clip.mode) throw new Error('Unexpected export mode. Check the clip before sharing and restart Pépite.');
    if (s.cur !== want) return await refreshList();
    if (document.activeElement && document.activeElement.blur) document.activeElement.blur();
    pushSel(); s.sel = { a: null, b: null };
    emit('sel');
    await refreshList();
  } catch (e) { toast(e.message, true); }
  finally { busyKeep(''); }
}
export async function unkeepCur() {
  const x = s.cur && s.list.sessions.find(x => x.name === s.cur.name);
  if (!x || !x.kept) return;
  try {
    await api.unkeepSession(x.name);
    toast('Let go. Rotation can delete this session again.');
    await refreshList();
  } catch (e) { toast(e.message, true); }
}
export async function removeImport() {
  const x = s.cur && s.list.sessions.find(x => x.name === s.cur.name);
  if (!x || !isImported() || isBusy()) return;
  const extras = x.sync ? 'thumbnails and saved log events' : 'thumbnails';
  if (!confirm(`Remove Pépite's local copy of "${x.label}" and its ${extras}? Your original and exported clips will stay on disk.`)) return;
  s.removing = true;
  emit('busy');
  try {
    await api.removeImport(x.name);
    await refreshList();
    if (s.cur?.name === x.name) location.hash = '';
    toast('Local copy removed.');
  } catch (e) { toast(e.message, true); }
  finally { s.removing = false; emit('busy'); }
}

// ---------- the strip's window ----------
// 2 minutes around the playhead, or the clip with room either side when the playhead is on it
export function zoomIn() {
  if (!s.dur) return;
  const t = v.currentTime, on = hasClip() && t >= s.sel.a - 30 && t <= s.sel.b + 30;
  const c = on ? (s.sel.a + s.sel.b) / 2 : t, w = on ? Math.max(120, (s.sel.b - s.sel.a) * 2.5) : 120;
  setView(c - w / 2, c + w / 2);
}
export const showAll = () => setView(0, s.dur);
export function zoomToSpan(x) { const pad = Math.max(2, (x.b - x.a) * .03); setView(x.a - pad, x.b + pad); seek(x.a); }

// ---------- getting around ----------
export function jumpNow() { if (s.dur && s.info && s.info.live) seek(Math.max(0, s.dur - 2)); }

// show a moment: zoom the strip to 2 minutes around it and play from just before
export function gotoMoment(e) {
  const t = Math.max(0, e.t - leadOf(e));
  if (span() > 600) setView(e.t - 60, e.t + 60);
  else if (t < s.view.a || e.t > s.view.b) setView(e.t - span() / 2, e.t + span() / 2);
  playFrom(t, e);
  caption(`${clockAt(e.t)} · ${evText(e)}`);
}
export function jumpMoment(dir) {
  if (!s.shown.length) return toast(s.events.length ? 'Select more filters to see moments.' : 'No moments in this recording. Use I and O to mark a clip.');
  const now = v.currentTime, i = currentMoment(now);
  const e = i >= 0 ? s.shown[i + dir]
    : dir > 0 ? s.shown.find(e => e.t > now) : s.shown.findLast(e => e.t < now);
  if (!e) return toast(dir > 0 ? 'No more moments after this point.' : 'No moments before this point.');
  gotoMoment(e);
}

// ---------- while a game records ----------
export async function tagNow() {
  try { const r = await api.tagNow(); toast(`Tagged (${r.count} this session)`); refreshList(); }
  catch (e) { toast(e.message, true); }
}
export async function splitNow() {
  try { const r = await api.splitNow(); toast(`Part ${r.part + 1} started`); refreshList(); }
  catch (e) { toast(e.message, true); }
}
