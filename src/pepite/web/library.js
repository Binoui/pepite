import { $, toast } from './dom.js';
import { clipTitle, clock, day, esc, fmtClip, fmtLen, plural, poster, startDate } from './format.js';
import { importRecording, saveProject, showInFolder } from './api.js';
import { refreshList } from './load.js';
import { s, isImported, on } from './state.js';

const picks = new Set();
let creating = false;

function openPart(name, part) {
  location.hash = new URLSearchParams({ s: name, p: part });
}

async function openRecording(files) {
  const button = $('openRecording'), status = $('importStatus'), page = s.route;
  if (page.page !== 'library') return toast('Open the Library to drop a recording.', true);
  if (button.disabled) return toast('Wait for the current import to finish.');
  const file = files[0];
  button.disabled = true;
  status.classList.remove('warn');
  try {
    if (files.length !== 1) throw new Error('Choose one recording at a time.');
    if (!/\.(mp4|mkv)$/i.test(file.name)) throw new Error('Choose an MP4 or MKV recording.');
    if (!file.size) throw new Error('This file is empty. Choose a finished recording.');
    status.textContent = `Copying ${file.name}…`;
    const { name } = await importRecording(file);
    await refreshList();
    if (!s.list.sessions.some(x => x.name === name)) throw new Error('Copy saved. Reload the Library to open it.');
    status.textContent = '';
    if (s.route === page) openPart(name, 0);
    else toast('Recording added to the Library.');
  } catch (e) {
    status.classList.add('warn');
    status.textContent = e.message;
    if (s.route !== page) toast(e.message, true);
  } finally { button.disabled = false; }
}

$('openRecording').onclick = () => $('recordingFile').click();
$('recordingFile').onchange = e => {
  if (e.target.files.length) openRecording(e.target.files);
  e.target.value = '';
};
window.addEventListener('dragover', e => {
  const types = e.dataTransfer.types;
  if (!types.includes('Files') && !types.includes('text/uri-list')) return;
  e.preventDefault();
  const ready = types.includes('Files') && s.route.page === 'library' && !$('openRecording').disabled;
  e.dataTransfer.dropEffect = ready ? 'copy' : 'none';
  $('importBox').classList.toggle('dragging', ready);
});
window.addEventListener('dragleave', e => {
  if (!e.relatedTarget) $('importBox').classList.remove('dragging');
});
window.addEventListener('drop', e => {
  const { types, files } = e.dataTransfer;
  if (!types.includes('Files') && !types.includes('text/uri-list')) return;
  e.preventDefault();
  $('importBox').classList.remove('dragging');
  if (!files.length) return toast('Drop a recording from your computer.', true);
  openRecording(files);
});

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
  box.innerHTML = s.list.sessions.length ? '' : `<div class="empty">No sessions yet.
    <a href="https://github.com/Binoui/pepite#set-up-background-recording" target="_blank" rel="noreferrer">Set up background recording</a>
    or try a sample with <code>pepite desktop --sample</code> in a terminal.</div>`;
  for (const x of s.list.sessions) {
    const at0 = startDate(x.name), date = `${day(at0)} · ${clock(at0)}`;
    const title = (x.label ? `<bdi>${esc(x.label)}</bdi>` : date) + ` <span class="game">${esc(x.game.title)}</span>`;
    if (x.parts.length <= 1) {
      const p = x.parts[0] || { live: x.live };
      const sum = summaryText(p.summary);
      box.appendChild(item('', `s:${x.name}:0`,
        `<div class="t">${title} ${p.live ? LIVE : ''}${x.kept ? KEPT : ''}</div>` +
        `<div class="m">${x.label ? date + ' · ' : ''}${metaLine(x.duration, clipsOf(x.name), x.tags)}</div>` +
        (sum ? `<div class="s">${sum}</div>` : '') + expiry(x),
        () => openPart(x.name, 0)));
    } else {
      const g = document.createElement('div');
      g.className = 'group';
      g.innerHTML = `<div class="t">${title} ${x.kept ? KEPT : ''}<span>${x.parts.length} parts · ${fmtLen(x.duration)}</span></div>` + expiry(x);
      box.appendChild(g);
      for (const p of [...x.parts].reverse()) {
        const at = new Date(at0.getTime() + p.offset * 1000), sum = summaryText(p.summary);
        box.appendChild(item('sub', `s:${x.name}:${p.part}`,
          `<div class="t">Part ${p.part + 1} · ${clock(at)} ${p.live ? LIVE : ''}</div><div class="m">${metaLine(p.duration, clipsOf(x.name, p.part), p.tags)}</div>` +
          (sum ? `<div class="s">${sum}</div>` : ''),
          () => openPart(x.name, p.part)));
      }
    }
  }
}

function openHeader() {
  const x = s.cur && s.list.sessions.find(x => x.name === s.cur.name);
  if (!x) return;
  const p = x.parts.find(p => p.part === s.cur.part) || x.parts[0] || {};
  $('openGame').textContent = x.game.title;
  const at0 = startDate(x.name), at = new Date(at0.getTime() + (p.offset || 0) * 1000);
  if (x.label) $('openTitle').textContent = x.label;
  else $('openTitle').innerHTML = `${day(at0)} · ${x.parts.length > 1 ? `Part ${p.part + 1} · ` : ''}${clock(at)} ${p.live ? LIVE : ''}${x.kept ? KEPT : ''}`;
  $('openMeta').innerHTML = [fmtLen(p.duration), summaryText(p.summary)].filter(Boolean).join(' · ');
  $('unkeep').hidden = !x.kept;
  $('removeImport').hidden = !isImported();
}

function selection() {
  $('selectionCount').textContent = picks.size ? `${picks.size} selected` : 'Select clips to start an edit';
  $('newProject').disabled = !s.list.projects || creating || !picks.size;
  $('clearPicks').hidden = !picks.size;
}

function clips() {
  const box = $('clips'), query = $('findClip').value.toLowerCase().trim();
  const matches = s.list.clips.filter(c => [clipTitle(c.file), c.file, c.note, c.game].join(' ').toLowerCase().includes(query));
  box.innerHTML = '';
  $('clipCount').textContent = matches.length;
  if (!matches.length) {
    box.innerHTML = '<div class="blank"></div>';
    box.firstChild.textContent = query ? 'No clips match your search.' : 'Open a session and export a moment. Your clips will appear here.';
  }
  for (const c of matches) {
    const title = clipTitle(c.file), card = document.createElement('article');
    card.className = 'clipCard';
    card.innerHTML = `<label class="cover">
      <img alt="" loading="lazy" ${s.list.projects ? `src="${poster(c.file)}"` : ''}>
      <input type="checkbox" aria-label="Select ${esc(c.file)}">
      <span class="length">${fmtClip(c.end - c.start)}</span>
      <span class="clipName">${esc(title)}</span>
    </label>
    <a target="_blank" rel="noopener" class="item playClip" href="/clip/${encodeURIComponent(c.file)}" aria-label="Play ${esc(c.file)}">▶</a>
    <div class="clipMeta">${[c.file.match(/^\d{4}-\d{2}-\d{2}/)?.[0], summaryText(c.summary)].filter(Boolean).join(' · ')}</div>
    ${c.note ? `<div class="clipNote">${esc(c.note)}</div>` : ''}`;
    card.querySelector('a').dataset.key = 'c:' + c.file;
    const pick = card.querySelector('input');
    pick.dataset.key = 'select:' + c.file;
    pick.checked = picks.has(c.file);
    pick.onchange = () => {
      if (pick.checked) picks.add(c.file); else picks.delete(c.file);
      selection();
    };
    box.append(card);
  }
  selection();
}

function projects() {
  const box = $('projects');
  if (!s.list.projects) {
    box.textContent = 'Restart the Pépite page service to enable Studio. You can keep recording.';
    return;
  }
  $('projectCount').textContent = s.list.projects.length;
  box.innerHTML = s.list.projects.length ? '' : '<p class="muted">Drafts and finished edits will appear here.</p>';
  for (const p of s.list.projects) {
    const status = p.versions.length ? plural(p.versions.length, 'version') : 'Draft';
    const a = document.createElement('a');
    a.href = '#studio=' + p.id;
    a.dataset.key = 'project:' + p.id;
    a.className = 'projectLink';
    a.innerHTML = `<span class="projectName">${esc(p.title)}</span><span>${status} · ${plural(p.clips.length, 'clip')}</span>`;
    box.append(a);
  }
}

async function start(files) {
  if (creating || !files.length) return;
  creating = true;
  const page = s.route;
  const trigger = page.page === 'library' ? $('newProject') : $('editSaved');
  trigger.disabled = true;
  try {
    const project = await saveProject({
      title: files.length === 1 ? clipTitle(files[0]).slice(0, 100) : 'New montage',
      format: files.length === 1 ? 'short' : 'montage',
      clips: files, brief: '',
    });
    if (!s.list.projects.some(p => p.id === project.id)) s.list.projects.unshift(project);
    if (s.route === page) {
      picks.clear();
      drawnClips = null;
      location.hash = 'studio=' + project.id;
    }
  } catch (e) { toast(e.message, true); }
  finally { creating = false; trigger.disabled = false; selection(); }
}

let drawn, drawnClips;
on('route list part saved', () => {
  $('inbox').textContent = s.list.inbox || '';
  $('splitbox').hidden = !s.list.live;
  if (s.route.page === 'clipper') {
    openHeader();
    $('savedClip').hidden = !s.lastSaved;
    $('editSaved').hidden = !s.list.projects;
    $('savedClip').firstElementChild.textContent = s.lastSaved ? 'Saved ' + s.lastSaved : '';
    return;
  }
  if (s.route.page !== 'library') return;
  const sig = JSON.stringify(s.list);
  if (drawn === sig) return;
  drawn = sig;
  const focused = document.activeElement?.dataset.key;
  const d = s.list.disk, gb = b => Math.round(b / 2 ** 30);
  const keptText = d?.kept ? ` · ${d.kept < 0.5 * 2 ** 30 ? '<1' : gb(d.kept)} GB kept` : '';
  $('disk').textContent = !d ? '' : `${gb(d.used)} of ${gb(d.cap)} GB used${keptText}` +
    (d.rate ? ` · room for about ${Math.max(0, Math.round((d.cap - d.used) / d.rate))} h of play` : '');
  $('quick').disabled = !s.list.sessions.length;
  $('sessionCount').textContent = s.list.sessions.length;
  sessions();
  projects();
  const next = JSON.stringify([!!s.list.projects, s.list.clips]);
  if (next !== drawnClips) {
    drawnClips = next;
    for (const file of picks) if (!s.list.clips.some(c => c.file === file)) picks.delete(file);
    clips();
  }
  if (focused) document.querySelector(`[data-key="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
});

$('quick').onclick = () => location.hash = 'quick';
$('back').onclick = () => location.hash = '';
$('newProject').onclick = () => start([...picks]);
$('editSaved').onclick = () => start([s.lastSaved]);
$('showInFolder').onclick = async () => {
  const file = s.lastSaved;
  if (!file) return;
  $('showInFolder').disabled = true;
  try { await showInFolder(file); }
  catch (e) { if (file === s.lastSaved) toast(e.message, true); }
  finally { $('showInFolder').disabled = false; }
};
$('clearPicks').onclick = () => { picks.clear(); clips(); };
$('findClip').oninput = clips;
