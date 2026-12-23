// The page. Each module draws its own part of it when state.js says something it shows has changed.
//
//   state.js     everything the page knows, and who is told when it changes
//   load.js      server -> state: the session list, the open part, its timeline
//   player.js    the video
//   actions.js   what keys, buttons and clicks on marks do
//   strip.js     the filmstrip             lanes.js     the game's lanes under it
//   overview.js  the whole part at a glance
//   controls.js  buttons, shortcuts, help
//   hash.js      the address remembers where you were
//   events.js    the open game's tables, and its moments' words and marks
//   api.js, dom.js, format.js   small shared pieces

import './library.js';
import './finder.js';
import './moments.js';
import './strip.js';
import './lanes.js';
import './overview.js';
import './controls.js';
import './sync.js';
import './hash.js';
import { refreshList } from './load.js';
import { emit } from './state.js';

window.addEventListener('resize', () => emit('resize'));
emit('time');  // first draw, with nothing open
refreshList();
setInterval(refreshList, 5000);
