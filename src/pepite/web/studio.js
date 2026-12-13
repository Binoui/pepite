import { preparePrompt, saveProject, handoff } from './api.js';
import { $, toast } from './dom.js';
import { clipTitle, esc, fmtClip, poster } from './format.js';
import { s, on } from './state.js';

const video = $('preview');
let project, timer, selected, request;

function status(text, warn = false) {
  $('savedState').textContent = text;
  $('savedState').classList.toggle('warn', warn);
}

function edit() {
  project.dirty = true;
  status('Unsaved');
  clearTimeout(timer);
  timer = setTimeout(save, 650);
}

export async function leaveStudio() {
  if (!project || (!project.dirty && !project.saving)) return true;
  return await save() || confirm('The draft could not be saved. Discard your changes and leave Studio?');
}

async function save() {
  clearTimeout(timer);
  const p = project;
  if (p.saving) return p.saving;
  p.saving = persist(p);
  try { return await p.saving; }
  finally { p.saving = null; }
}

async function persist(p) {
  while (p.dirty) {
    if (!$('projectTitle').value.trim()) {
      status('Name your project', true);
      return false;
    }
    const change = {
      id: p.id, rev: p.rev, clips: p.clips, title: $('projectTitle').value.trim(),
      format: $('projectFormat').value, brief: $('brief').value,
    };
    status('Saving…');
    p.dirty = false;
    try {
      const updated = await saveProject(change);
      p.rev = updated.rev;
      const i = s.list.projects.findIndex(x => x.id === updated.id);
      if (i >= 0) s.list.projects[i] = updated;
    } catch (e) {
      p.dirty = true;
      if (project === p) { status('Unsaved', true); toast(e.message, true); }
      return false;
    }
    if (p !== project) return false;
  }
  status('Saved');
  return true;
}

function preview(kind, file) {
  selected = { kind, file };
  const path = kind === 'clip' ? '/clip/' : '/render/' + project.id + '/';
  if (file) {
    const url = path + encodeURIComponent(file);
    if (video.getAttribute('src') !== url) video.src = url;
    $('openVideo').href = url;
  } else {
    video.removeAttribute('src');
    video.load();
  }
  $('openVideo').hidden = !file;
  const source = kind === 'clip' && s.list.clips.find(c => c.file === file);
  $('previewInfo').textContent = file ? [file, source?.note].filter(Boolean).join(' · ') : 'Choose an available clip or version.';
  for (const [i, row] of [...$('sourceList').children].entries()) {
    const active = kind === 'clip' && project.clips[i] === file;
    row.classList.toggle('current', active);
    row.querySelector('button').setAttribute('aria-pressed', active);
  }
  for (const b of $('versions').querySelectorAll('button')) {
    b.setAttribute('aria-pressed', kind === 'render' && b.dataset.file === file);
  }
}

function sources() {
  const box = $('sourceList'), files = project.clips;
  $('timelineHint').hidden = !project.timeline;
  $('projectFormat').disabled = project.timeline;
  const clips = new Map(s.list.clips.map(c => [c.file, c]));
  box.replaceChildren();
  $('sourceCount').textContent = files.length;
  for (const [i, file] of files.entries()) {
    const c = clips.get(file);
    const row = document.createElement('div');
    row.className = 'source';
    row.innerHTML = `<button class="choose" ${c ? '' : 'disabled'}>
      ${c ? `<img alt="" src="${poster(file)}">` : ''}
      <span>${esc(clipTitle(file))}<small>${c ? fmtClip(c.end - c.start) : 'Missing clip'}</small></span>
    </button>
    <div class="tools" ${project.timeline || files.length === 1 ? 'hidden' : ''}>
      <button aria-label="Move up" ${i ? '' : 'disabled'}>↑</button>
      <button aria-label="Move down" ${i + 1 < files.length ? '' : 'disabled'}>↓</button>
      <button ${files.length === 1 ? 'disabled' : ''}>Remove</button>
    </div>`;
    const [choose, up, down, remove] = row.querySelectorAll('button');
    choose.onclick = () => preview('clip', file);
    up.onclick = () => rearrange(i, i - 1);
    down.onclick = () => rearrange(i, i + 1);
    remove.onclick = () => rearrange(i, null);
    box.append(row);
  }
  const add = $('addClip');
  add.replaceChildren(new Option('Choose from Library', ''));
  for (const file of clips.keys()) if (!files.includes(file)) add.add(new Option(file, file));
  add.disabled = project.timeline || add.options.length === 1;
  add.parentElement.hidden = add.disabled;
  const missing = files.some(f => !clips.has(f));
  $('prepare').disabled = missing;
  $('handoffHint').textContent = missing ? 'Add a replacement and remove missing clips before you prepare a prompt.'
    : 'Review the instructions before copying or sending them to an agent.';
  if (selected.kind === 'clip' && (!files.includes(selected.file) || !clips.has(selected.file))) {
    preview('clip', files.find(f => clips.has(f)));
  } else preview(selected.kind, selected.file);
}

function rearrange(from, to) {
  const [file] = project.clips.splice(from, 1);
  if (to != null) project.clips.splice(to, 0, file);
  edit();
  sources();
}

function versions(p) {
  $('versionCount').textContent = p.versions.length;
  const box = $('versions');
  box.textContent = p.versions.length ? '' : 'Finished MP4s will appear here.';
  p.versions.forEach((file, i) => {
    const button = document.createElement('button');
    button.className = 'b';
    button.dataset.file = file;
    button.title = file;
    button.textContent = 'Version ' + (p.versions.length - i);
    button.onclick = () => preview('render', file);
    box.append(button);
  });
  $('history').innerHTML = (p.history || []).map(h =>
    `<details><summary>${esc(h.action)} · ${esc(h.time)}</summary><p>${esc(h.brief || h.title)}</p>${esc(h.version)}</details>`).join('');
  if (selected.kind === 'render' && !p.versions.includes(selected.file)) selected = { kind: 'clip' };
}

let seen = '';
on('route', () => {
  clearTimeout(timer);
  $('review').close();
  video.pause();
  video.removeAttribute('src');
  video.load();
  project = request = null;
  if (s.route.page !== 'studio') return;
  const p = s.list.projects.find(x => x.id === s.route.id);
  project = { id: p.id, rev: p.rev, clips: [...p.clips], dirty: false, timeline: !!p.sequence };
  selected = p.versions.length ? { kind: 'render', file: p.versions[0] } : { kind: 'clip' };
  $('projectTitle').value = p.title;
  $('projectFormat').value = p.format;
  $('brief').value = p.brief;
  status('Saved');
  seen = '';
  sync();
});

function sync() {
  if (!project) return;
  const p = s.list.projects.find(x => x.id === project.id);
  if (!p) { status('Project unavailable', true); return; }
  const sig = JSON.stringify([s.list.clips, p.versions, p.history]);
  if (sig === seen) return;
  seen = sig;
  versions(p);
  sources();
}
on('list', sync);

$('addClip').onchange = e => {
  if (!e.target.value) return;
  project.clips.push(e.target.value);
  edit();
  sources();
};
for (const name of ['projectTitle', 'projectFormat', 'brief']) $(name).oninput = edit;
$('saveDraft').onclick = save;
window.addEventListener('beforeunload', e => {
  if (project?.dirty || project?.saving) e.preventDefault();
});

$('prepare').onclick = async () => {
  const p = project;
  if (!await save() || p !== project) return;
  try {
    const data = await preparePrompt({ id: p.id, rev: p.rev });
    if (p !== project) return;
    if (p.dirty || p.saving || p.rev !== data.rev) return toast('The brief changed. Review it again.');
    request = { id: data.id, rev: data.rev, version: data.version, token: data.token };
    $('copyPrompt').disabled = false;
    $('prompt').value = data.prompt;
    $('sendT3').hidden = !data.target;
    $('sendT3').disabled = false;
    $('sendT3').textContent = data.thread ? 'Send revision to T3' : 'Send to T3';
    $('agentInfo').textContent = data.target
      ? 'T3 will use the project ' + data.target + '. Your agent can read the listed files and send content to its provider.'
      : 'Paste this prompt into an agent with access to your clips. Set PEPITE_T3_PROJECT to send directly to T3.';
    $('result').textContent = '';
    $('review').showModal();
  } catch (e) { toast(e.message, true); }
};
$('closeReview').onclick = () => $('review').close();
$('copyPrompt').onclick = async () => {
  const pending = request;
  try {
    await navigator.clipboard.writeText($('prompt').value);
  } catch {
    $('prompt').select();
    $('result').textContent = 'Press Ctrl+C to copy the selected prompt.';
    return;
  }
  if (pending !== request) return;
  $('result').textContent = 'Prompt copied.';
  if (!$('sendT3').disabled) {
    $('sendT3').disabled = true;
    try { await handoff({ ...pending, action: 'copy' }); }
    catch (e) { if (pending === request) $('result').textContent = 'Copied. Could not record this version. ' + e.message; }
  }
};
$('sendT3').onclick = async () => {
  const pending = request;
  $('sendT3').disabled = true;
  $('result').textContent = 'Sending…';
  try {
    await handoff({ ...pending, action: 't3' });
    if (pending === request) $('result').textContent = 'Sent. Follow the edit in T3. The video will appear under Versions.';
  } catch (e) {
    if (pending === request) $('result').textContent = e.message;
  }
};
