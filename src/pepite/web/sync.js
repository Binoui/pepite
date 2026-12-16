import * as api from './api.js';
import { $, toast } from './dom.js';
import { fmt } from './format.js';
import { refreshList, refreshSync } from './load.js';
import { v } from './player.js';
import { s, emit, isBusy, isImported, on } from './state.js';

const panel = $('logPanel'), status = $('logStatus'), choices = $('logEvent');
let preview = null;

function clearPreview() {
  preview = null;
  choices.replaceChildren();
  $('logPreview').hidden = true;
  status.textContent = '';
}

function expand(open) {
  panel.hidden = !open;
  $('syncLog').setAttribute('aria-expanded', open);
  if (open) v.pause();
  else clearPreview();
}

function frameReady() {
  return v.paused && !v.seeking && !v.error && v.readyState >= v.HAVE_CURRENT_DATA && v.currentTime < s.info.duration;
}

function frame() {
  if ($('logPreview').hidden) return;
  const ready = frameReady();
  $('logFrame').textContent = ready ? `Paused at ${fmt(v.currentTime, 2)}` : 'Pause on the matching frame.';
  $('logMatch').disabled = !ready || !choices.value || isBusy();
}
on('time goto busy', frame);
for (const event of ['loadeddata', 'seeking', 'seeked', 'error']) v.addEventListener(event, frame);
choices.onchange = frame;

on('route part', () => expand(false));
on('part info busy', () => {
  const button = $('syncLog');
  button.hidden = !isImported() || !s.info;
  if (button.hidden) { $('logError').textContent = ''; return; }
  const { sync, sync_error } = s.info;
  button.textContent = s.syncing ? 'Saving sync…' : sync ? 'Adjust WoW sync' : 'Sync WoW log';
  button.disabled = s.syncing;
  $('logError').textContent = sync_error || '';
  $('logLinked').hidden = !sync;
  $('logAnchor').textContent = sync ? `${sync.anchor} at ${fmt(sync.video_t, 2)} in the video` : '';
  $('logEarlier').disabled = isBusy() || !sync || sync.video_t < 0.1;
  $('logLater').disabled = isBusy() || !sync || sync.video_t + 0.1 >= s.info.duration;
  $('logDetach').disabled = $('chooseLog').disabled = choices.disabled = isBusy();
  $('chooseLog').textContent = sync ? 'Replace log' : 'Choose log';
  if (preview && preview.revision !== sync?.revision) {
    clearPreview();
    if (!s.syncing) status.textContent = 'The sync changed. Choose your log again.';
  }
});

$('syncLog').onclick = () => expand(panel.hidden);
$('chooseLog').onclick = () => { v.pause(); $('logFile').click(); };
$('logFile').onchange = async e => {
  const file = e.target.files[0];
  e.target.value = '';
  if (!file || panel.hidden || isBusy()) return;
  clearPreview();
  if (!/\.txt$/i.test(file.name) || !file.size || file.size > 64 * 2 ** 20) {
    status.classList.add('warn');
    status.textContent = 'Choose a nonempty .txt combat log up to 64 MiB.';
    return;
  }
  status.classList.remove('warn');
  status.textContent = 'Reading log…';
  const draft = { file, revision: s.info.sync?.revision };
  preview = draft;
  try {
    const { sha256, anchors } = await api.previewLog(s.cur.name, file);
    if (preview !== draft) return;
    if (!anchors.length) throw new Error('No matching events found. Choose another log.');
    draft.sha256 = sha256;
    status.textContent = file.name;
    choices.add(new Option('Choose the matching event', ''));
    for (const a of anchors) choices.add(new Option(`${a.text} · ${a.clock}`, a.index));
    $('logPreview').hidden = false;
    frame();
  } catch (e) {
    if (preview !== draft) return;
    clearPreview();
    status.classList.add('warn');
    status.textContent = e.message;
  }
};

async function update(save, success) {
  if (isBusy() || !isImported() || !s.info) return;
  const want = s.cur;
  s.syncing = true;
  emit('busy');
  try {
    await save(want.name, s.info.sync);
    if (s.cur === want && success) {
      expand(false);
      toast(success);
    }
  } catch (e) {
    if (s.cur === want) toast(e.message, true);
  }
  try {
    await Promise.all([refreshList(), s.cur === want && refreshSync()]);
  } finally {
    s.syncing = false;
    emit('busy');
  }
}

$('logMatch').onclick = () => {
  if (!preview?.sha256 || !choices.value || !frameReady()) return;
  update(name => api.attachLog(name, preview, choices.value, v.currentTime, preview.revision),
    'WoW log synced. Check another marker near the end.');
};
const adjust = delta => update((name, sync) => api.adjustLog(name, sync.revision, sync.video_t + delta));
$('logEarlier').onclick = () => adjust(-0.1);
$('logLater').onclick = () => adjust(0.1);
$('logDetach').onclick = () => {
  if (confirm('Detach this log and remove its saved events? You will need the log file to match again.')) {
    update((name, sync) => api.detachLog(name, sync.revision), 'WoW log detached.');
  }
};
