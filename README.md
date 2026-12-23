# Pépite

Pépite is a local World of Warcraft clip editor for Linux.
Find a play in a recording, save a clip, and use one or more clips in a Studio project.
You can [open your own recording](#open-a-recording) or [try a sample](#try-a-sample) without WoW or a recorder.

- If you enable background recording, `gpu-screen-recorder` records the screen and the game's sound
  in 6 s HLS pieces while a supported game runs.
- The oldest sessions are deleted once the folder passes a size cap (120 GB by default).
- Keep any range of a session (`K`) as a hardlinked session that rotation never deletes until you let it go.
- **Alt+F10** opens Pépite on the last 30 s. **Alt+F12** tags the moment right after a play.
  **Alt+F11** starts a new part of a long session.
- Pépite draws the game's lanes under the timeline. Exported clips get a `.json` beside them with
  the moments inside the clip.
- The Python service uses the standard library and listens on 127.0.0.1 only.
  The web app needs no build step. Linux users can also try the [native app](#native-clipper).

## Install

On **Arch Linux x86_64**, the [Arch package](packaging/arch/INSTALL.md) installs
the desktop and web editors together. You can [build the bundle](CONTRIBUTING.md#build-the-arch-package)
from a checkout. Choose one installation method so the desktop and service stay in sync.

### Install from source with uv

Install `uv` and FFmpeg with `ffprobe`, `libx264` and AAC support. On Arch Linux, run

```bash
sudo pacman -S --needed ffmpeg uv
uv tool install git+https://github.com/Binoui/pepite
```

This puts `pepite` in `~/.local/bin`. Run `pepite open` for the web editor or
install the [native Clipper](#native-clipper) and run `pepite desktop`.
Both commands reuse the local Pépite service or start it through your systemd user session.
Opening either editor leaves the recorder alone.

## Open a recording

1. Run `pepite open`. If Clipper opens a session, choose **Library**.
2. Choose **Open recording** or drop one MP4 or MKV onto the Library. Use H.264 video
   with either no audio or one AAC track. Pépite copies MP4s and remuxes MKVs to MP4
   without re-encoding.
3. Press **I** at the start of the play and **O** at the end. Press **P** to preview,
   then choose **Export clip**. You can trim with or without a combat log.

The web and native editors share the copy. You can move the original after import.
Keep originals outside the recorder folder. Its automatic cleanup still applies to
timestamped recordings already there.

Copies use extra space under `PEPITE_INBOX/.imports`, outside the recorder's size cap.
For an MKV, allow twice the file size during import. Pépite removes the temporary MKV
after it creates the MP4.
To free that space, open the recording in the web editor and choose **Remove copy**.
Your original and any clips you exported stay intact.

### Match a WoW combat log to a recording

1. Open the imported recording in the web Clipper. Pause on a kill you recognize.
2. Click **Sync WoW log**, then **Choose log**. Pick a .txt file from the same fight
   (up to 64 MiB). Find the kill by time and name, then click **Match to paused frame**.
3. Check another moment near the end. If all markers are early or late by the same
   amount, use **Adjust WoW sync** to move them in steps of 0.1 seconds.
   If the gap grows, check for a different fight or a pause in the recording.
   A single offset cannot correct drift.

Both editors use the saved timing when you reopen the recording. Pépite keeps
parsed events with its local copy. It omits the party roster and raw log lines.
Player names can still appear in saved events and in the JSON
beside exported clips. Choose the log again to include later entries. If you have
the wrong log, choose **Detach log** and keep trimming with **I** and **O**.

To try this on any recording at least 16 seconds long, use the
[synthetic combat log](tests/fixtures/wow-v22.txt). Match Ash at 2.5 seconds.
Ember should appear at 8.5 seconds. Turn on **Interrupts** to see Gale at 15.5 seconds.
The test covers combat log version 22 (build field `1.60.1`, project ID `18`).
We have only tested this import format with synthetic data.

## Try a sample

Install the [native Clipper](#native-clipper) and FFmpeg with the `libx264` encoder. Then run

```bash
pepite desktop --sample
```

Pépite generates a short video and a synthetic WoW combat log. Press **Ctrl+2** to
open **Clip**, then choose **Clip** beside the double kill. Press **P** to preview
the cut and **Ctrl+Enter** to export it.
The MP4 and JSON stay in the `sample` folder under your export folder, normally
`~/Videos/pepite/sample`. Run the sample command again to see those clips in its Library.
Closing the window removes the temporary recording and log. The sample uses its own
local server and needs no systemd session or Hyprland.

## Set up background recording

Recording requires Hyprland and a systemd user session. On Arch Linux, install

```bash
sudo pacman -S --needed libnotify
yay -S gpu-screen-recorder      # AUR
mkdir -p ~/Videos/wow-sessions
```

Add these lines to `~/.config/hypr/hyprland.conf`. On Omarchy, `bindings.conf`
and `autostart.conf` work too. For the Arch package, replace each
`~/.local/bin/pepite` below with `/usr/bin/pepite`.

```ini
env = PEPITE_DIR,/home/YOU/Videos/wow-sessions
env = PEPITE_WOW,/path/to/World of Warcraft

exec-once = ~/.local/bin/pepite autostart

bind = ALT, F10, exec, ~/.local/bin/pepite open
bind = ALT, F11, exec, ~/.local/bin/pepite split
bind = ALT, F12, exec, ~/.local/bin/pepite tag
```

Log out and back in to run the autostart command. Start WoW and use `/combatlog`
in game if you want the timeline lanes.

## Find a play across recordings

In the web Library, choose **Find a play**. Pick a play and add any details you
remember, then choose **Find plays**. Pépite searches local WoW combat logs
and [synced imports](#match-a-wow-combat-log-to-a-recording). **Library date**
uses the day the recording started or the day you imported the video.

| To find | Choose | Add |
|---|---|---|
| A double kill in Arathi Basin | Double kill or more | Map or zone `AB` |
| A flag run with Skull of Impending Doom | Flag carry | Map or zone `WSG` and spell or item `Skull` |
| Interrupts of Holy Light | Interrupt | Spell or item `Holy Light` |
| Deaths during a boss fight | Death | The boss name |

Finder counts killing blows on different players with up to 10 seconds
between each kill. It recognizes the Skull by its logged spell, Flee.
The carry duration covers the time shown in the log and recording.
Check the video to see whether you scored.

Open a result to preview the suggested cut in Clipper. It includes up to
15 seconds of setup and 5 seconds after the play, within the current part.
Drag the handles to adjust the cut, then choose **Export clip** to save it.
Return to **Library** to try another result. Choose **Search again**
after you add a log. Saved clips stay under **Clips** even if the original
recording expires. If an older import has markers but Finder misses its
plays, match the log again to save the detailed events.

## Clip a WoW moment

Open the [Library](http://127.0.0.1:8765/) to browse sessions, clips, and projects.
Choose a session to open Clipper. **Alt+F10** and **Quick clip** select the last 30 seconds
of the live recording or the most recent available session.

1. Click a moment to watch it. You can browse other moments without changing your cut.
2. Click **Clip** beside a moment to select up to 20 seconds before it and 4 seconds after it.
   For a tag, Pépite selects up to 30 seconds before it and 2 seconds after it.
3. Drag the gold handles to trim the clip. Press **P** to preview it.
4. Choose **Export clip** to save the MP4 and its inbox metadata.

Without a combat log, use **I** and **O** to set the start and end. Press **B** for the last 30 seconds
before the playhead. Press **Ctrl+Z** to undo a cut.

### Choose how to export

Both editors start with **Exact cut**. Pépite re-encodes the selected frames as
H.264 and any audio as AAC. This takes longer. Use it when footage outside
the marks must stay out of the MP4.

**Fast copy** keeps the original streams. It can start at an earlier keyframe
and include frames or audio after the end mark. Press **P** to preview the
extra footage without moving your marks. Switch back to **Exact cut** if you
want to exclude it.

After export, choose **Show in folder** to select the MP4. This needs `gdbus`
and a file manager that supports `org.freedesktop.FileManager1`. Share just the
MP4 to leave out the local JSON files, which can include player names.

### Read the gameplay behind a clip

When Pépite can match WoW gameplay to a clip, it saves a second file beside
the video. For example, `duel.json` holds the inbox entry and
`duel.pepite.json` holds the spells, health snapshots and effects that
overlap the video. A flag carry can start before the clip. Times in this
file follow the saved MP4, including any extra footage from Fast copy.

The [optional WoW addon](docs/wow-addon.md) can supply in-game tags and
results that the combat log leaves out. After a reload or logout, run
`pepite retag --gameplay` to refresh earlier exports. It leaves the video,
the original inbox entry and hand-edited companions alone.
See the [clip format and reader](docs/clip-format/README.md) for a short
timeline and an example search.

## Native Clipper

The optional Rust app uses GPUI for the window and libmpv for playback on Wayland or X11.
It reads recordings, tags and game moments from the same local service as the web app.
Both apps share a Library. The desktop app can also [edit and export montages](#native-studio).

If you installed the Arch package, run `pepite desktop` and skip the build steps.

To build from a checkout, install Rust through rustup. The `native` directory selects the Rust version.
You also need a C toolchain, pkg-config, libmpv, libxcb, libxkbcommon with X11 support and a Vulkan driver.
On Arch, the library packages are `mpv`, `libxcb`, `libxkbcommon` and `libxkbcommon-x11`.

If an older Pépite service is running, finish any exports and run `systemctl --user stop pepite`
before the first launch. The next launch from this checkout loads the new Studio endpoints.
The recorder keeps running.

```bash
(cd native && cargo build --release --locked)
PATH="$PWD/native/target/release:$PATH" uv run pepite desktop
```

If the current service is already running,
open `native/target/release/pepite-desktop` directly with the same `PEPITE_PORT`.
To keep the binary on your path, run `(cd native && cargo install --locked --path .)`
and include Cargo's bin directory in `PATH`.

### Library

The desktop app opens on **Saved clips**. Use **↑** and **↓** to browse, **Space** to play
or pause and **Ctrl+F** to search. Click **+** or press **A** to add the current clip to
the montage. Previewing a different clip leaves the numbered order alone. Drag the shots
in the strip to reorder them, then choose **Open in Studio** or press **Enter**.

Use **Ctrl+1** for Library, **Ctrl+2** for Clip and **Ctrl+3** for Studio. Switching modes
pauses playback. Your picks, unfinished trims and undo history stay in memory while the
window is open. If you quit with picks or unexported cuts, Pépite asks before discarding
them. Save a Studio project to continue it another day.

### Clip

If you have recordings but no saved clips, Library opens on **Recordings**. Select
a part or use **Import** (**Ctrl+I**) to copy an MP4 or MKV. You can also drop the file
into the window. To add a WoW log to an import, pause on a recognizable event, choose
**Sync WoW log** (**Ctrl+G**) and click the matching event. Open the web editor to
[adjust an existing sync](#match-a-wow-combat-log-to-a-recording).

Opening a live recording leaves it unmarked. **Last 30s** in Library marks the end
of the latest recording. **Alt+F10** does the same
when the desktop window receives the shortcut. A system-wide **Alt+F10** binding can
still open the web Clipper.

**Game timeline** starts with the whole part in view.
Turn the wheel to zoom at the pointer. To keep a marker in place as you zoom,
point at it first. **Zoom to playhead** shows up to a minute around playback.
Drag the chart or its time labels to pan.
You can also scroll sideways or hold **Shift** and turn the wheel.
To return to playback at the same zoom, click **Center on playhead**.
Click **Show all** to see the whole part again. The video ruler and your cut stay in place.

Click a marker to watch the lead-in. Click elsewhere on the game timeline to seek.
The shaded box shows which part of the recording the video ruler covers.
For WoW, the green bars show damage dealt and healing. The pink bars show damage taken.

Use the arrows in **Moments** to visit each event, including events that share a marker.
**Return to cut** takes you back to your trim. Choose **Clip** beside a moment or press
**C** on the selected moment to mark a new range. **Keep range** protects footage from
automatic cleanup. **Reopen cut** on a saved clip takes you back to its source if available.
Drag the gold handles or press **I** and **O**. Choose **E** for Exact cut or **F** for
Fast copy. Press **P** to preview and **Ctrl+Enter** to export. Give the same cut a
different name to save a second copy. Press **S** to show the saved clip in its
folder. The 960 × 540 preview uses software rendering. Both
[export modes](#choose-how-to-export) use the source resolution.

Drag across the **Video trim** ruler to scrub. Turn the mouse wheel to zoom at the pointer.
When zoomed in, drag the time labels to pan without moving the playhead.
You can also hold **Shift** and scroll or drag on the timeline.
Press **Z** to show the whole recording.
On recordings longer than a minute, press **Z** again to zoom to one minute.

Use **Space** to play or pause, **←** and **→** to move one second, and **J** and **L**
to move ten. **N** and **Shift+N** jump between moments.
**B** selects up to 30 seconds before the playhead. **Ctrl+Z** undoes a trim.
**R** refreshes the list. An open live part refreshes automatically.

## Native Studio

1. From **Saved clips**, choose **Open in Studio** to start a montage or **Add to project**
   to extend one. Studio opens each full MP4, including any footage before the marked start.
   Use **Add clips** to return to Library and append shots to an open edit.
2. Drag a cut along the timeline to move it. **Alt+←** and **Alt+→** move it one place.
   **Ctrl+D** duplicates it with independent trims. **Delete** removes it from the montage.
3. Click the timeline to seek. Press **I** or **O** to trim the current cut at the playhead.
   Drag either handle under **Cut** to bring footage back. **Ctrl+Z** undoes an edit.
4. Press **Home** then **Space** to watch the sequence. Click the title to rename it.
   **Ctrl+S** saves. From **Cut**, **Esc** saves and returns to Library. Reopen a saved
   montage from **Projects**.
5. To prepare editing instructions, type or paste them in **Brief**. Review the prompt
   and copy it if needed. Pépite sends nothing from this panel. **Esc** returns to the cut.
6. Press **Ctrl+Enter** to save and export. In **Versions**, open a render or copy its path.

A montage has one track with up to 50 cuts of at least 0.1 seconds each. Originals stay intact.
FFmpeg writes a new 1080p30 H.264 file with stereo AAC to `studio/<project-id>/renders/`
in the inbox for each export. Clips without audio play silently in the export.

## Make an edit in web Studio

For a montage saved with native cuts, you can still change its title or brief and watch exported
versions here. Open it in the desktop app to edit the sequence.

1. In Library, select one or more clips. Use the play button to watch a clip in a new tab.
2. Choose **Open in Studio**. You can also open Studio after an export in Clipper.
3. Name the project and choose a vertical Short, a highlight, or a montage.
   Use the arrows to change the order. The player shows one source or finished version at a time.
4. Describe what you want the viewer to notice. Studio saves your draft as you type.
5. Choose **Review prompt**. Check the instructions, local paths, clip notes, and game events.
   For WoW clips with [gameplay data](#read-the-gameplay-behind-a-clip), Studio includes a
   short summary for each cut and the path to the full `.pepite.json` file.
   Studio lists up to 12 moments per cut, with priority for outcomes such as kills and captures.
   Times refer to the original MP4, even if you trimmed the clip.
6. Choose **Copy prompt** and paste it into an editing agent that can access those files.
   The agent needs its own video tools and access to the output directory.
7. Reopen the project from Library. Select a finished MP4 under **Versions** to watch it.
   To request a revision, change the brief and review a new prompt.

Pépite stores drafts, handoff history, and renders under `studio/<project-id>/` in the inbox.
The agent must place its finished MP4 in the project's `renders/` directory.
Studio picks up new files on the next refresh. You can also put an MP4 there yourself.
Projects refer to the original clips by filename. Removing a recording leaves exported clips intact.
If you move a clip, put it back or add a replacement and remove the missing source.

### Send a brief to T3 Code

Install the `t3` command and set up an editing project in T3 Code on the same machine.
Set `PEPITE_T3_PROJECT` to that project's absolute path or ID before starting Pépite.
If the page service is already running, restart just that service to read the setting.
Choose **Review prompt**, then **Send to T3**. Follow the conversation and approve any tool requests in T3.
Later requests for that edit go to the same thread while the target stays the same.

If the gameplay file changes before you send the prompt, review the prompt again.
Studio skips unreadable gameplay files and files over 2 MiB. You can still send the clip notes and events.

Your agent runs with its own permissions. It can read local media and the full gameplay file,
including player names, and send content to its provider.
Review the prompt before you send it. Provider charges may apply.
Pépite does not need your API key.

<details>
<summary>Experimental Counter-Strike 2 support</summary>

Pépite can also collect CS2 maps, rounds, kills, deaths, and bomb events while you record.
Run `pepite setup cs2` once. The command prints the path to the config it installs.
Restart the game to load the config. If setup cannot find CS2 through Steam, set
`PEPITE_CS2` to the `Counter-Strike Global Offensive` folder and run setup again.
To use a custom `PEPITE_CS2_PORT`, set the same value for setup and the recorder.

</details>

## Update

For the Arch package, follow the [upgrade and rollback instructions](packaging/arch/INSTALL.md#upgrade-roll-back-or-remove).
For a uv installation, run the following commands.

```bash
uv tool install --reinstall git+https://github.com/Binoui/pepite
systemctl --user stop pepite pepite-recorder
```

Run `pepite autostart` to resume background recording, or open either editor to start only the editor service.
If you use [native Clipper](#native-clipper), update it with the service. Older versions
cannot open a Library that contains imported recordings.

Coming from **clipdesk** (the name before 0.2): install as above, then change `clipdesk` to `pepite` in your
Hyprland lines and `CLIPDESK_` to `PEPITE_` in your settings. Until you do, the old command and the old
settings still work. Run `pepite autostart` to replace the old `clipdesk` and `wow-recorder` services.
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
| `PEPITE_DIR` | `~/Videos/wow-sessions` | recording folder. Pépite keeps using `/mnt/storage/wow-sessions` if it already exists |
| `PEPITE_INBOX` | `~/Videos/pepite` | where exported clips and projects go |
| `PEPITE_T3_PROJECT` | unset | optional T3 Code project path or ID for direct handoff |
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

See [Contributing](CONTRIBUTING.md) to try a sample session without running WoW or recording your screen.

```bash
git clone https://github.com/Binoui/pepite && cd pepite
uv run pytest                   # needs ffmpeg for the export tests
uv tool install --editable .    # the pepite command then runs this checkout
```

The tests build throwaway sessions and game logs, start a real server on them and check what the
page gets, so they hold whatever the code behind the API looks like. The recorder is tested with a
stand-in for `gpu-screen-recorder`.

The native window tests also need Xvfb, xdotool and ImageMagick 7. They use a private display
and test recordings. From the repository root, run

```bash
(cd native && cargo test --locked && cargo build --locked)
PEPITE_DESKTOP="$PWD/native/target/debug/pepite-desktop" uv run pytest -q
```

```
native/src/
  main.rs           window lifecycle, per-recording drafts and clip commands
  library.rs        mode changes, playback, ordered picks and project selection
  ingest.rs         file picker, drop handling and matching log events
  ui.rs             GPUI controls and video ruler
  ui/library.rs     Library navigation, gallery and projects
  ui/library/       saved clip review, montage picks and recording cards
  ui/overview.rs    game timeline, combat activity and moment markers
  cut.rs            in and out marks, trim handles and zoom
  desk.rs           the local service API and montage playback URLs
  desk/ingest.rs    recording and combat log uploads
  montage.rs        ordered source ranges, selection and undo history
  studio.rs         montage editing, project saves and sequence playback
  studio/view.rs    GPUI sequence, trim controls, brief and versions
  player.rs         libmpv playback on a worker thread
src/pepite/
  cli.py            the pepite command: hotkeys, autostart, the two services
  sample.py         a synthetic WoW recording and a private server for the native Clipper
  config.py         every setting, read once from the environment
  imports.py        local copies of MP4 and MKV recordings
  store.py          the sessions folder: pieces, parts, splits, tags, pruning (its layout is at the top)
  clock.py          the time bases: wall clock, session, part, clip
  recorder.py       starts and stops gpu-screen-recorder with the game
  timeline.py       the game's events lined up with a recording
  export.py         cutting a clip, timing its events and writing its .json
  gameplay.py       publishing local .pepite.json files for editors
  studio.py         project files and version discovery
  montage.py        source checks and FFmpeg montage export
  handoff.py        edit prompts, request history, and optional T3 handoff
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

- Keep the server on the Python standard library and the web app in plain modules.
- The Clipper API and timeline use part seconds. Inbox events use clip seconds. Every conversion goes through `clock.py`.
- A page module never calls another one to redraw. It changes `state.js` and says what changed.
- Only `store.py` knows the session layout. It reads the session's `game` file and uses `wow` for older
  sessions without one. `config.py` holds the game environment defaults.
- Game-specific timeline behaviour and presentation live in `games/`. The page draws what each game declares.

### Adding a game

A game is a folder under `src/pepite/games/` and one entry in `GAMES`. The entry holds the process names
and sound to record, a timeline builder, and two tables: the lanes, in draw order, and the kinds of spans and
moments, with the words, colours and mark shapes the page draws. `games/wow/__init__.py` is the example and
the docstring of `games/__init__.py` is the contract. A builder can read a game log or take the session's
events, as CS2 does. It returns times in seconds from the start of the requested video range.
The WoW builder uses the [recording clock](docs/wow-addon.md#how-tag-timing-works) to account for PC clock changes.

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

## License

Pépite's own code is available under the [MIT License](LICENSE).
Third-party dependencies retain their own licenses.

The web player includes [hls.js 1.5.17](https://github.com/video-dev/hls.js/tree/v1.5.17).
Its [copyright notices](src/pepite/web/third_party/hls.js/LICENSE) and
[Apache 2.0 license](src/pepite/web/third_party/hls.js/Apache-2.0.txt) ship with the player.
