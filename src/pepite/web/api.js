// The server's API (src/pepite/server.py). Every time it gives or takes is in seconds into the part.

async function request(path, options) {
  let r, j;
  try { r = await fetch(path, options); }
  catch (e) { throw new Error('Pépite server is not answering.'); }
  try { j = await r.json(); }
  catch (e) { throw new Error(r.status === 404 ? 'That recording is not there any more.' : `Pépite server answered ${r.status}.`); }
  if (j.error) throw new Error(j.error);
  return j;
}
const call = (path, body) => request(path, body ? {
  method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body),
} : {});
const of = (name, part) => `?name=${encodeURIComponent(name)}&part=${part}`;

export const getState = () => call('/api/state');
export const getGames = () => call('/api/games');
export const getPart = (name, part) => call('/api/part' + of(name, part));
export const getTimeline = (name, part) => call('/api/timeline' + of(name, part));
export const findPlays = query => call('/api/find', query);
export const importRecording = file => request('/api/import', {
  method: 'POST', body: file,
  headers: { 'Content-Type': 'application/octet-stream', 'X-Pepite-Filename': encodeURIComponent(file.name) },
});
export const removeImport = name => call('/api/remove-import', { name });
const sendLog = (action, name, file, headers) => request(`/api/log-${action}/${encodeURIComponent(name)}`, {
  method: 'POST', body: file, headers: { 'Content-Type': 'application/octet-stream', ...headers },
});
export const previewLog = (name, file) => sendLog('preview', name, file);
export const attachLog = (name, { file, sha256 }, index, time, revision) => sendLog('attach', name, file, {
  'X-Pepite-Sha256': sha256, 'X-Pepite-Index': index, 'X-Pepite-Time': time, 'X-Pepite-Revision': revision ?? 'none',
});
export const adjustLog = (name, revision, video_t) => call('/api/log-adjust', { name, revision, video_t });
export const detachLog = (name, revision) => call('/api/log-detach', { name, revision });
export const previewExport = clip => call('/api/export-preview', clip);
export const exportClip = clip => call('/api/export', clip);
export const showInFolder = file => call('/api/show-in-folder', { file });
export const keepRange = range => call('/api/keep', range);  // { name, part, start, end }
export const unkeepSession = name => call('/api/unkeep', { name });
export const tagNow = () => call('/api/tag', {});
export const splitNow = () => call('/api/split', {});

export const saveProject = draft => call('/api/project', draft);
export const preparePrompt = project => call('/api/prompt', project);
export const handoff = request => call('/api/handoff', request);
