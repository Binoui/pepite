# Pépite

Pépite records World of Warcraft in the background on Linux (Hyprland).
Pick a kill, an interrupt, or a boss fight in your combat log and export the play as an MP4.

- While a supported game runs, `gpu-screen-recorder` records the screen and the game's sound into 6 s HLS pieces.
  Nothing to start or stop; a crash loses at most the last few seconds.
- The oldest sessions are deleted once the folder passes a size cap (120 GB by default).
- Keep any range of a session (`K`) as a hardlinked session that rotation never deletes until you let it go.
- **Alt+F10** opens Pépite on the last 30 s. **Alt+F12** tags the moment right after a play.
  **Alt+F11** starts a new part of a long session.
- Pépite draws the game's lanes under the timeline. Exported clips get a `.json` beside them with
  the moments inside the clip.
- Python with no dependencies, and a page with no build step. Listens on 127.0.0.1 only.

## Needs

Hyprland, `gpu-screen-recorder`, `ffmpeg`, `uv`, `libnotify`, systemd user session.
On Omarchy / Arch:

```bash
sudo pacman -S --needed ffmpeg uv libnotify
yay -S gpu-screen-recorder      # AUR
```

## Install

```bash
uv tool install git+https://github.com/Binoui/pepite
mkdir -p ~/Videos/wow-sessions
```

That puts a `pepite` command in `~/.local/bin`. Add to `~/.config/hypr/hyprland.conf`
(on Omarchy, `bindings.conf` and `autostart.conf` work too):

```ini
env = PEPITE_DIR,/home/YOU/Videos/wow-sessions
env = PEPITE_WOW,/path/to/World of Warcraft

exec-once = ~/.local/bin/pepite autostart

bind = ALT, F10, exec, ~/.local/bin/pepite open
bind = ALT, F11, exec, ~/.local/bin/pepite split
bind = ALT, F12, exec, ~/.local/bin/pepite tag
```

Reload Hyprland (or log out and back in), start WoW, and turn on combat logging in game (`/combatlog`)
if you want the timeline lanes.

## Clip a WoW moment

Pépite opens the live recording or your latest WoW session. Use **All sessions** to open another recording.

1. Click a moment to watch it. You can browse other moments without changing your cut.
2. Click **Clip** beside a moment to select up to 20 seconds before it and 4 seconds after it.
   For a tag, Pépite selects up to 30 seconds before it and 2 seconds after it.
3. Drag the gold handles to trim the clip. Press **P** to preview it.
4. Choose **Export clip** to save the MP4 and a JSON file with the events in the clip.

Without a combat log, use **I** and **O** to set the start and end. Press **B** for the last 30 seconds
before the playhead. Press **Ctrl+Z** to undo a cut.

<details>
<summary>Experimental Counter-Strike 2 support</summary>

Pépite can also collect CS2 maps, rounds, kills, deaths, and bomb events while you record.
Run `pepite setup cs2` once. The command prints the path to the config it installs.
Restart the game to load the config. If setup cannot find CS2 through Steam, set
`PEPITE_CS2` to the `Counter-Strike Global Offensive` folder and run setup again.
To use a custom `PEPITE_CS2_PORT`, set the same value for setup and the recorder.

</details>

## Update

```bash
uv tool install --reinstall git+https://github.com/Binoui/pepite
systemctl --user stop pepite pepite-recorder   # they come back on the next Alt+F10 or login
```

Coming from **clipdesk** (the name before 0.2): install as above, then change `clipdesk` to `pepite` in your
Hyprland lines and `CLIPDESK_` to `PEPITE_` in your settings. Until you do, the old command and the old
settings still work, and the first `pepite` command stops the old `clipdesk` and `wow-recorder` services.
Your sessions and clips stay where they are (`~/Videos/clipdesk` is still used if it exists).

Coming from the version that was a git clone with `recorder.sh`: install as above, change the four
Hyprland lines from `.../recorder.sh <command>` to `~/.local/bin/pepite <command>`, stop the two
services once, and delete the clone. Until the lines are changed, the clone's `recorder.sh` passes them on
to the new command. Your sessions and clips stay as they are.

## Settings

All optional, set as environment variables (the `env =` lines above). Every `PEPITE_*` and `GSR_*`
variable is passed on to both background services.

| Variable | Default | What |
| --- | --- | --- |
| `PEPITE_DIR` | `/mnt/storage/wow-sessions` | where sessions are recorded, **set this** |
| `PEPITE_INBOX` | `~/Videos/pepite` | where exported clips go |
| `PEPITE_WOW` | a Steam/Proton prefix path | your WoW install folder, for the combat logs (**set this**) |
| `PEPITE_CAP_GB` | `120` | delete the oldest sessions past this size |
| `PEPITE_PROC` | `Wow.exe` | WoW process name that starts a recording |
| `PEPITE_AUDIO` | `World of Warcraft` | PipeWire application whose sound is recorded for WoW |
| `PEPITE_CS2` | found through Steam | your Counter-Strike 2 install folder, for `pepite setup cs2` |
| `PEPITE_CS2_PORT` | `8766` | loopback port for CS2 Game State Integration POSTs |
| `PEPITE_CS2_PROC` | `cs2` | CS2 process name that starts a recording |
| `PEPITE_PORT` | `8765` | Pépite port |
| `PEPITE_HOST` | (any) | only autostart on the machine with this hostname |
| `GSR_MONITOR` | DP-3 if present, else the focused one | monitor to record (`hyprctl monitors`) |

If your WoW clips are silent, check the application's name with `gpu-screen-recorder --list-application-audio`
and set `PEPITE_AUDIO` to it. Counter-Strike 2 records the PipeWire application `Counter-Strike 2`, a name
not yet checked in a real match.

Logs: `journalctl --user -u pepite-recorder -u pepite -f`.

## Working on it

```bash
git clone https://github.com/Binoui/pepite && cd pepite
uv run pytest                   # needs ffmpeg for the export tests
uv tool install --editable .    # the pepite command then runs this checkout
```

The tests build throwaway sessions and game logs, start a real server on them and check what the
page gets, so they hold whatever the code behind the API looks like. The recorder is tested with a
stand-in for `gpu-screen-recorder`.

```
src/pepite/
  cli.py            the pepite command: hotkeys, autostart, the two services
  config.py         every setting, read once from the environment
  store.py          the sessions folder: pieces, parts, splits, tags, pruning (its layout is at the top)
  clock.py          the time bases: wall clock, session, part, clip
  recorder.py       starts and stops gpu-screen-recorder with the game
  timeline.py       the game's events lined up with a recording
  export.py         cutting a clip (ffmpeg stream copy, no re-encode) and its .json
  desk.py           what the page can ask for, as plain data
  server.py         HTTP around desk.py: one line per route
  ffmpeg.py         duration, one frame, a cut
  games/            the game registry, and what a game declares (its docstring is the contract)
  games/wow/        WoW's tables in __init__.py; its combat log: parse.py reads a file as it grows,
                    timeline.py builds the lanes
  games/cs2/        CS2's tables and events.jsonl contract in __init__.py
                    timeline.py builds the lanes. collect.py handles GSI and setup.
  web/              the page: index.html, style.css and one module per part of it (main.js lists them)
tests/

<sessions folder>/<start time>/game   the recorded game's id
<sessions folder>/<start time>/events.jsonl   CS2 events in wall-clock order
<sessions folder>/<start time>/keep   JSON marker that exempts a kept session from pruning
```

Rules that keep it small:

- No runtime dependencies and no build step: the server is the standard library, the page is plain modules.
- The API and the page only speak part seconds. Every conversion goes through `clock.py`.
- A page module never calls another one to redraw. It changes `state.js` and says what changed.
- Only `store.py` knows the session layout. It reads the session's `game` file and uses `wow` for older
  sessions without one. `config.py` holds the game environment defaults.
- Game-specific timeline behaviour and presentation live in `games/`. The page draws what each game declares.

`web/hls.min.js` is [hls.js](https://github.com/video-dev/hls.js) (Apache-2.0).

### Adding a game

A game is a folder under `src/pepite/games/` and one entry in `GAMES`. The entry holds the process names
and sound to record, a timeline builder, and two tables: the lanes, in draw order, and the kinds of spans and
moments, with the words, colours and mark shapes the page draws. `games/wow/__init__.py` is the example and
the docstring of `games/__init__.py` is the contract. A builder can read a game log or take the session's
events, as CS2 does. It returns everything between wall-clock `t0` and `t0 + dur`, in seconds from `t0`.

```
{"lanes": {"where": [{"a": 10.0, "b": 100.0, "kind": "bg", "label": "Alterac Valley"}, ...],
           "action": {"up": [n, ...], "down": [n, ...]}},
 "moments": [{"t": 36.0, "kind": "kill", "who": "Bar", "multi": 2}, ...]}
```

Every kind the builder emits has to be in the game's tables. A span's `label` is optional. A moment's
sentence may read fields specific to its kind, such as `who`. Emit each field the sentence reads.
The `tag` kind is reserved for your tags. An undeclared kind makes `/api/timeline` fail.
`GET /api/games` gives the page the tables. `GET /api/timeline` gives the page every declared lane in order
with its text ready to display.
