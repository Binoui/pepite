import { findPlays } from './api.js';
import { $ } from './dom.js';
import { clock, day, esc, fmt, plural, startDate } from './format.js';
import { on, s } from './state.js';

const form = $('finder'), status = $('findStatus'), results = $('findResults');
const pages = $('findPages'), previous = $('findPrevious'), next = $('findNext'), pageSize = 25;
let page = null;

function filtersChanged() {
  page = null;
  results.replaceChildren();
  pages.hidden = true;
  $('findPlays').textContent = 'Find plays';
  const action = $('findAction').value;
  const opponent = $('findOpponent'), spell = $('findSpell');
  opponent.parentElement.hidden = opponent.disabled = ['death', 'flag'].includes(action);
  spell.parentElement.hidden = spell.disabled = ['death', 'kill', 'double', 'triple'].includes(action);
  status.classList.remove('warn');
  status.textContent = action === 'flag' ? 'Try an item you used while carrying the flag.' :
    action === 'interrupt' ? 'Try the spell you stopped, like Holy Light.' : 'Fill in any details you remember.';
}

function expand(open) {
  form.hidden = !open;
  $('openFinder').setAttribute('aria-expanded', open);
  if (open && page) search(page.offset);
  $(open ? 'findAction' : 'openFinder').focus();
}

function sourceSignature() {
  return JSON.stringify(s.list.sessions.filter(x => x.game.id === 'wow').map(x => [
    x.name, x.sync?.revision, x.parts.map(p => [p.part, p.offset, p.live ? null : [p.duration, p.summary]]),
  ]));
}

function playLink({ name, part, t, start, end, zone, boss, reason, revision }) {
  const x = s.list.sessions.find(x => x.name === name);
  if (!x || (x.sync?.revision ?? null) !== revision || !x.parts.some(p => p.part === part)) return null;
  const date = startDate(name);
  const partName = x.parts.length === 1 ? 'Part 1' : `Part ${part + 1} of ${x.parts.length}`;
  const detail = [zone, boss, x.label, day(date), clock(date), partName];
  const a = document.createElement('a');
  a.className = 'item';
  a.dataset.key = `play:${name}:${part}:${t}`;
  const link = new URLSearchParams({
    s: name, p: part, t: start, v: `${Math.max(0, start - 5)}-${end + 5}`, c: `${start}-${end}`,
  });
  if (revision) link.set('sync', revision);
  a.href = '#' + link;
  a.innerHTML = `<span class="playTime">${fmt(t)}</span>
    <span><b>${esc(reason)}</b><small>${esc(detail.filter(Boolean).join(' · '))}</small></span>
    <span class="openPlay">Open in Clipper</span>`;
  return a;
}

async function search(offset) {
  const request = { offset, sources: sourceSignature() };
  page = request;
  results.replaceChildren();
  pages.hidden = true;
  status.classList.remove('warn');
  status.textContent = 'Searching WoW logs…';
  $('findPlays').textContent = 'Search again';
  try {
    const query = { game: 'wow', opponent: '', spell: '', ...Object.fromEntries(new FormData(form)), offset };
    const data = await findPlays(query);
    if (page !== request) return;
    const links = data.results.map(playLink);
    if (links.includes(null)) throw new Error('A recording changed. Search again to refresh the matches.');
    results.append(...links);
    previous.disabled = offset === 0;
    next.disabled = !data.more;
    pages.hidden = previous.disabled && next.disabled;
    if (!links.length) status.textContent = offset ? 'No more matches. Try the previous page.' :
      'No matching plays. Try fewer filters or check that the recording has a WoW combat log.';
    else status.textContent = (pages.hidden ? '' : `Page ${offset / pageSize + 1} · `) + plural(links.length, 'play');
  } catch (e) {
    if (page !== request) return;
    status.classList.add('warn');
    status.textContent = e.message;
  }
}

form.oninput = e => { if (page || e.target === $('findAction')) filtersChanged(); };
form.onsubmit = e => { e.preventDefault(); search(page?.offset ?? 0); };
form.onkeydown = e => { if (e.key === 'Escape') expand(false); };
$('openFinder').onclick = () => expand(form.hidden);
$('closeFinder').onclick = () => expand(false);
$('clearFinder').onclick = () => { form.reset(); filtersChanged(); $('findAction').focus(); };
previous.onclick = () => search(page.offset - pageSize);
next.onclick = () => search(page.offset + pageSize);

on('route', () => {
  if (page && !form.hidden && s.route.page === 'library') search(page.offset);
});
on('list', () => {
  if (page && !form.hidden && s.route.page === 'library' && page.sources !== sourceSignature()) search(page.offset);
});
filtersChanged();
