// The sidebar's first view: sessions and their parts, exported clips, disk room, and the live bar.

import { $ } from './dom.js';
import { clock, day, esc, fmtClip, fmtLen, plural, startDate } from './format.js';
import { openPart } from './load.js';
import { s, emit, isCur, on } from './state.js';

const LIVE = '<span class="badge live">LIVE</span>';
const KEPT = '<span class="badge kept">KEPT</span>';

function summaryText(x) {
  if (!x || !x.places) return '';
  return [...x.places.map(p => esc(p.name) + (p.n > 1 ? ` ×${p.n}` : '')),
    ...x.counts.map(c => esc(plural(c.n, c.one, c.many)))].join(' · ');
}
function metaLine(len, clips, tags) {
  return [fmtLen(len), clips ? plural(clips, 'clip') : '', tags ? `<span class="tags">${plural(tags, 'tag')}</span>` : '']
    .filter(Boolean).join(' · ');
}
// the recorder deletes the oldest sessions when the folder is full: say when this one goes
function expiry(x) {
  if (x.kept) return '';
  const d = s.list.disk;
  if (!d || !d.rate || x.room == null) return '';
  const h = x.room / d.rate;
  if (h >= 12) return '';
  return `<div class="w">${h < 0.5 ? 'Deleted as soon as the recorder needs room' : `Deleted after about ${Math.round(h)} h more play`}</div>`;
}
function item(cls, key, html, onclick) {
  const b = document.createElement('button');
  b.className = 'item ' + cls; b.type = 'button'; b.dataset.key = key; b.innerHTML = html;
  b.onclick = onclick;
  return b;
}

function sessions() {
  const box = $('sessions');
  const clipsOf = (name, part) => s.list.clips.filter(c => c.session === name && (part == null || (c.part || 0) === part)).length;
  box.innerHTML = s.list.sessions.length ? '' : '<div class="empty">No recordings yet. Sessions appear here when World of Warcraft starts.</div>';
  for (const x of s.list.sessions) {
    const at0 = startDate(x.name), title = `${day(at0)} · ${clock(at0)}`;
    if (x.parts.length <= 1) {
      const p = x.parts[0] || { live: x.live };
      const sum = summaryText(p.summary);
      box.appendChild(item(isCur(x.name, 0) ? 'on' : '', `s:${x.name}:0`,
        `<div class="t">${title} ${p.live ? LIVE : ''}${x.kept ? KEPT : ''}</div><div class="m">${metaLine(x.duration, clipsOf(x.name), x.tags)}</div>` +
        (sum ? `<div class="s">${sum}</div>` : '') + expiry(x),
        () => openPart(x.name, 0)));
    } else {
      const g = document.createElement('div');
      g.className = 'group';
      g.innerHTML = `<div class="t">${title} ${x.kept ? KEPT : ''}<span>${x.parts.length} parts · ${fmtLen(x.duration)}</span></div>` + expiry(x);
      box.appendChild(g);
      for (const p of [...x.parts].reverse()) {
        const at = new Date(at0.getTime() + p.offset * 1000), sum = summaryText(p.summary);
        box.appendChild(item('sub' + (isCur(x.name, p.part) ? ' on' : ''), `s:${x.name}:${p.part}`,
          `<div class="t">Part ${p.part + 1} · ${clock(at)} ${p.live ? LIVE : ''}</div><div class="m">${metaLine(p.duration, clipsOf(x.name, p.part), p.tags)}</div>` +
          (sum ? `<div class="s">${sum}</div>` : ''),
          () => openPart(x.name, p.part)));
      }
    }
  }
}

function clips() {
  const box = $('clips');
  box.innerHTML = s.list.clips.length ? '' : '<div class="empty">None yet. A clip you export shows up here and in the inbox.</div>';
  for (const x of s.list.clips.slice(0, 30)) {
    const a = document.createElement('a');
    a.className = 'item clip'; a.href = '/clip/' + encodeURIComponent(x.file); a.target = '_blank'; a.dataset.key = 'c:' + x.file;
    const sum = summaryText(x.summary);
    a.innerHTML = `<div class="t"></div><div class="m">${fmtClip(x.end - x.start)} long${sum ? ` · ${sum}` : ''}</div>` + (x.note ? '<div class="n"></div>' : '');
    a.querySelector('.t').textContent = x.file;
    if (x.note) a.querySelector('.n').textContent = x.note;
    box.appendChild(a);
  }
}

// the open part, above its moments
function openHeader() {
  const x = s.cur && s.list.sessions.find(x => x.name === s.cur.name);
  if (!x) return;
  const p = x.parts.find(p => p.part === s.cur.part) || x.parts[0] || {};
  $('openGame').textContent = x.game.title;
  const at0 = startDate(x.name), at = new Date(at0.getTime() + (p.offset || 0) * 1000);
  $('openTitle').innerHTML = `${day(at0)} · ${x.parts.length > 1 ? `Part ${p.part + 1} · ` : ''}${clock(at)} ${p.live ? LIVE : ''}${x.kept ? KEPT : ''}`;
  $('openMeta').innerHTML = [fmtLen(p.duration), summaryText(p.summary)].filter(Boolean).join(' · ');
  $('unkeep').hidden = !x.kept;
}

let drawn = '';
function render() {
  const sig = JSON.stringify([s.list, s.cur]);
  if (sig === drawn) return;
  drawn = sig;
  // the lists are rebuilt: keep the keyboard where it was
  const focused = document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.key : null;
  $('inbox').textContent = s.list.inbox || '';
  $('splitbox').hidden = !s.list.live;
  const d = s.list.disk, gb = b => Math.round(b / 2 ** 30);
  const keptText = d && d.kept ? ` · ${d.kept < 0.5 * 2 ** 30 ? '<1' : gb(d.kept)} GB kept` : '';
  $('disk').textContent = !d ? '' : `${gb(d.used)} of ${gb(d.cap)} GB used${keptText}` +
    (d.rate ? ` · room for about ${Math.max(0, Math.round((d.cap - d.used) / d.rate))} h of play` : '');
  sessions(); clips(); openHeader();
  if (focused) { const el = document.querySelector(`[data-key="${CSS.escape(focused)}"]`); if (el) el.focus(); }
}

on('list part', render);
on('side', () => {
  $('viewSessions').hidden = s.side !== 'sessions';
  $('viewMoments').hidden = s.side !== 'moments';
});
$('back').onclick = () => { s.side = 'sessions'; emit('side'); };
