// Element lookup and the two ways the page speaks up.

export const $ = id => document.getElementById(id);

let toastTimer, captionTimer;

export function toast(text, err) {
  const t = $('toast');
  t.textContent = text; t.className = 'toast show' + (err ? ' err' : '');
  clearTimeout(toastTimer); toastTimer = setTimeout(() => t.className = 'toast', err ? 6000 : 3500);
}

// a line over the video, where you are looking after a jump
export function caption(text) {
  const c = $('cap');
  clearTimeout(captionTimer);
  c.textContent = text;
  c.classList.toggle('show', !!text);
  if (text) captionTimer = setTimeout(() => c.classList.remove('show'), 4000);
}
