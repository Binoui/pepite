// Moments, and the tables of the game they come from. The game's moments come worded by the server as
// { t, kind, text, multi? }. Your tags are { t, kind: 'tag' } and worded here.

import { esc } from './format.js';
import { s } from './state.js';

// your tags, the hotkey's marks: the same in every game. A game's kinds say where they go among its own.
const TAG = { id: 'tag', color: 'var(--tag)', hit: 3, mark: { shape: 'bar', w: 4, h: 14 }, overview: true,
  legend: 'Your tag', chip: { label: 'Tags', one: 'tag', many: 'tags', picked: true } };

const LEAD = 6;      // a jump lands this many seconds before the moment, to see the build-up
const TAG_LEAD = 20; // a tag is pressed after the play, so land well before it
export const leadOf = e => e.kind === 'tag' ? TAG_LEAD : LEAD;

export function currentMoment(now) {
  const cue = s.cue;
  if (cue && now <= cue.t) {
    const i = s.shown.findIndex(e => e.t === cue.t && e.kind === cue.kind);
    if (i >= 0) return i;
  }
  return s.shown.findLastIndex(e => e.t <= now && now <= e.t + 10);
}

export const evText = (e, short) => e.kind !== 'tag' ? e.text : short ? 'Your tag' : 'Your tag (the play is just before it)';

const made = new Map();
export function tablesOf(id) {
  if (made.has(id)) return made.get(id);
  const g = Object.hasOwn(s.games, id) ? s.games[id] : { title: id, lanes: [], kinds: [] };
  const kinds = g.kinds.map(k => k.id === 'tag' ? TAG : k);
  if (!kinds.includes(TAG)) kinds.push(TAG);
  const others = kinds.filter(k => k !== TAG), chips = kinds.filter(k => k.chip);
  const top = [...others.filter(k => !k.mark).reverse(), ...others.filter(k => k.mark).reverse(), TAG];
  const places = g.lanes.find(l => l.places);
  const tables = { id, title: g.title,
    lanes: new Map(g.lanes.map(l => [l.id, l])),
    kinds: new Map(kinds.map(k => [k.id, k])),
    chips: [...chips.filter(k => k.chip.picked), ...chips.filter(k => !k.chip.picked)],
    picked: chips.filter(k => k.chip.picked).map(k => k.id),
    legend: kinds.filter(k => k.legend),
    rank: new Map(top.map((k, i) => [k.id, i])),
    places: places ? { id: places.id, kinds: places.kinds, between: places.places.between } : null };
  made.set(id, tables);
  return tables;
}

export const titles = () => Object.values(s.games).map(g => g.title).join(', ').replace(/, ([^,]*)$/, ' or $1');

export const dot = (k, multi) =>
  `<i class="dot${multi ? ' multi' : ''}" data-shape="${k.mark ? k.mark.shape : 'circle'}" style="--c:${esc(k.dot || k.color)}"></i>`;

// The mark under the mouse at time t, with pps pixels per second: the one drawn on top among those the
// pointer touches, else the nearest within 6 px. laneOnly: only the kinds drawn in the moments row.
export function eventNear(events, t, pps, laneOnly) {
  const g = s.game;
  let hit = null, hitRank = -Infinity, near = null, nearD = 6;
  for (const e of events) {
    const k = g.kinds.get(e.kind);
    if (laneOnly && !k.mark) continue;
    const d = Math.abs(e.t - t) * pps;
    if (d > 6) continue;
    const rank = g.rank.get(e.kind) * 100 - d;
    if (d <= k.hit + 1 && rank > hitRank) { hit = e; hitRank = rank; }
    if (d <= nearD) { near = e; nearD = d; }
  }
  return hit || near;
}
