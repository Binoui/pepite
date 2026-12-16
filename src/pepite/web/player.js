// The video: loading a part (HLS while it is pieces, a plain file for old sessions), playing and seeking.

import { $ } from './dom.js';
import { s, emit, setDur } from './state.js';

export const v = $('v');
let hls = null;
let stopTimer;
let stopAt = null;   // where playback of the clip stops
let startAt = null;  // where to start once the video knows its length

// a line in place of the video; null takes it away
export function message(text) {
  $('msg').hidden = text == null;
  if (text != null) $('msg').textContent = text;
}

export function unload() {
  s.cue = null;
  if (hls) { hls.destroy(); hls = null; }
  v.removeAttribute('src'); v.load();
  stopAt = null;
}

export function load(url, at) {
  startAt = at;
  if (url.endsWith('.m3u8') && window.Hls && Hls.isSupported()) {
    hls = new Hls({ startPosition: at, backBufferLength: 120 });
    hls.on(Hls.Events.LEVEL_LOADED, (e, d) => setDur(d.details.totalduration));
    hls.on(Hls.Events.LEVEL_UPDATED, (e, d) => setDur(d.details.totalduration));
    hls.on(Hls.Events.ERROR, (e, d) => {
      if (!d.fatal) return;
      if (d.type === Hls.ErrorTypes.NETWORK_ERROR) hls.startLoad();
      else if (d.type === Hls.ErrorTypes.MEDIA_ERROR) hls.recoverMediaError();
      else message('Could not play this: ' + d.details);
    });
    hls.loadSource(url);
    hls.attachMedia(v);
  } else {
    v.src = url;
  }
}

const play = () => { const p = v.play(); if (p) p.catch(() => {}); };
export function togglePlay() {
  if (!s.dur) return;
  s.pendingPreview = null;
  if (v.paused) play(); else v.pause();
}
export function seek(t, cue = null) {
  s.pendingPreview = null;
  stopAt = null;
  s.cue = cue;
  v.currentTime = Math.min(s.dur, Math.max(0, t));
  emit(cue ? 'goto' : 'time');
}
export function playFrom(t, cue) { seek(t, cue); play(); }
export function playSpan(a, b) { seek(a); stopAt = b; play(); }

v.addEventListener('loadedmetadata', () => {
  if (startAt == null) return;
  if (isFinite(v.duration) && !hls) setDur(v.duration);
  if (!hls) v.currentTime = startAt;
  startAt = null;
  message(null); emit('time');
});
v.addEventListener('durationchange', () => { if (isFinite(v.duration) && !hls) setDur(v.duration); });
v.addEventListener('error', () => { if (!hls && s.cur) message('This browser could not play the video.'); });
v.addEventListener('click', togglePlay);
function checkPreviewEnd() {
  clearTimeout(stopTimer);
  if (stopAt == null) return;
  const remaining = stopAt - v.currentTime;
  if (remaining <= 0) {
    const end = stopAt;
    stopAt = null;
    v.pause();
    v.currentTime = end;
  } else if (!v.paused) {
    stopTimer = setTimeout(checkPreviewEnd, Math.max(5, remaining * 1000));
  }
}
v.addEventListener('timeupdate', () => { checkPreviewEnd(); emit('time'); });
v.addEventListener('playing', checkPreviewEnd);
v.addEventListener('play', () => emit('time'));
v.addEventListener('pause', () => emit('time'));
setInterval(() => { if (!v.paused) emit('time'); }, 100);
