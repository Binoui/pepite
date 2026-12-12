// Numbers and times as text.

export const pad = n => String(n).padStart(2, '0');
export const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
export const plural = (n, one, many) => `${n} ${n === 1 ? one : many || one + 's'}`;

// 1:02:03.4
export const fmt = (s, dec = 1) => {
  if (s == null || !isFinite(s)) return '–';
  const q = 10 ** dec;
  s = Math.floor(Math.max(0, s) * q + 1e-6) / q;
  const h = Math.floor(s / 3600), m = Math.floor(s % 3600 / 60), ss = (s % 60).toFixed(dec).padStart(dec + 3, '0');
  return h ? `${h}:${pad(m)}:${ss}` : `${m}:${ss}`;
};
export const fmtShort = s => {
  const h = Math.floor(s / 3600), m = Math.floor(s % 3600 / 60), sec = Math.floor(s % 60);
  return h ? `${h}:${pad(m)}:${pad(sec)}` : `${m}:${pad(sec)}`;
};
export const fmtLen = s => {
  if (s == null) return '';
  if (s < 60) return `${Math.round(s)} s`;
  const minutes = Math.round(s / 60);
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
};
export const fmtSpan = s => s < 90 ? `${Math.round(s)} s` : s < 5400 ? `${Math.round(s / 60)} min` : fmtLen(s);
export const fmtClip = s => s < 60 ? `${s.toFixed(1)} s` : fmt(s);
export const num = x => x >= 1e6 ? (x / 1e6).toFixed(1) + 'M' : x >= 1e3 ? (x / 1e3).toFixed(1) + 'k' : String(Math.round(x));

// a session is named after the moment it started
export const startDate = name => {
  const m = name.match(/^(\d{4})-(\d\d)-(\d\d)_(\d\d)-(\d\d)-(\d\d)/);
  return m ? new Date(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6]) : new Date();
};
export const day = d => d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' });
export const clock = d => d.toTimeString().slice(0, 5);

export const clipTitle = file => file.replace(/^\d{4}-\d{2}-\d{2}_/, '').replace(/-1\.mp4$|\.mp4$/, '').replaceAll('-', ' ');
export const poster = file => '/poster/' + encodeURIComponent(file) + '.jpg';
