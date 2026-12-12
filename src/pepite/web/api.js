// The server's API (src/pepite/server.py). Every time it gives or takes is in seconds into the part.

async function call(path, body) {
  let r, j;
  try { r = await fetch(path, body ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) } : {}); }
  catch (e) { throw new Error('Pépite server is not answering.'); }
  try { j = await r.json(); }
  catch (e) { throw new Error(r.status === 404 ? 'That recording is not there any more.' : `Pépite server answered ${r.status}.`); }
  if (j.error) throw new Error(j.error);
  return j;
}
const of = (name, part) => `?name=${encodeURIComponent(name)}&part=${part}`;

export const getState = () => call('/api/state');
export const getGames = () => call('/api/games');
export const getPart = (name, part) => call('/api/part' + of(name, part));
export const getTimeline = (name, part) => call('/api/timeline' + of(name, part));
export const exportClip = clip => call('/api/export', clip);  // { name, part, start, end, label, note }
export const keepRange = range => call('/api/keep', range);  // { name, part, start, end }
export const unkeepSession = name => call('/api/unkeep', { name });
export const tagNow = () => call('/api/tag', {});
export const splitNow = () => call('/api/split', {});

export const saveProject = draft => call('/api/project', draft);
export const preparePrompt = project => call('/api/prompt', project);
export const handoff = request => call('/api/handoff', request);
