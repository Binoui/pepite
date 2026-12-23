# Pépite

Pépite is a native World of Warcraft clip editor and background recorder built with GPUI and libmpv.
Find a play across recordings, cut clips with synchronized combat timelines, and arrange or hand off edits in Studio.
You can [open your own recording](#open-a-recording) or [try a sample](#try-a-sample) without WoW or a recorder.

- If you enable background recording on Linux, `gpu-screen-recorder` records the screen and the game's sound
  in 6 s HLS pieces while a supported game runs.
- The oldest sessions are deleted once the folder passes a size cap (120 GB by default).
- Keep any range of a session as a hardlinked session that rotation never deletes until you choose **Unkeep**.
- **Alt+F10** opens Pépite. **Alt+F12** tags the moment right after a play.
  **Alt+F11** starts a new part of a long session.
- Pépite draws the game's combat activity and moments under the timeline. Exported WoW clips get
  inbox metadata (`.json`) and rich gameplay timelines (`.pepite.json`) beside the MP4.
- The local Python API service uses the standard library and listens on `127.0.0.1` only.

## Install

On **Arch Linux x86_64**, the [Arch package](packaging/arch/INSTALL.md) installs
the desktop app and local service together. You can [build the bundle](CONTRIBUTING.md#build-the-arch-package)
from a checkout. Choose one installation method so the desktop app and service stay in sync.

### Build from source

Install `uv`, Rust via `rustup` (`native/rust-toolchain.toml` pins the toolchain), FFmpeg with `ffprobe`,
`libx264` and AAC support, a C toolchain, `pkg-config`, `libmpv`, `libxcb`, `libxkbcommon` with X11 support,
and a Vulkan driver. On Arch Linux:

```bash
sudo pacman -S --needed ffmpeg uv rustup clang pkgconf mpv libxcb libxkbcommon libxkbcommon-x11 vulkan-icd-loader
uv tool install git+https://github.com/Binoui/pepite
```

From a checkout, build the GPUI binary and launch Pépite:

```bash
(cd native && cargo build --release --locked)
PATH="$PWD/native/target/release:$PATH" uv run pepite open
```

To keep `pepite-desktop` on your path, run `(cd native && cargo install --locked --path .)`
and include Cargo's bin directory in `PATH`. `pepite open` and `pepite desktop` reuse the local
`pepite` service or start it through your systemd user session without starting capture.
Without systemd, keep `pepite serve` running in another terminal and launch `pepite-desktop` directly
with the same `PEPITE_PORT`.

## Try a sample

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

## Open a recording

1. Run `pepite open`.
2. Choose **Import** (**Ctrl+I**) or drop one MP4 or MKV onto the window. Use H.264 video
   with either no audio or one AAC track. Pépite copies MP4s and remuxes MKVs to MP4
   without re-encoding.
3. Press **I** at the start of the play and **O** at the end. Press **P** to preview,
   then press **Ctrl+Enter** or choose **Export clip**. You can trim with or without a combat log.

Copies use extra space under `PEPITE_INBOX/.imports`, outside the recorder's size cap.
For an MKV, allow twice the file size during import. Pépite removes the temporary MKV
after it creates the MP4. To free that space, switch **Recordings** to list view and choose **Remove**.
Your original and any clips you exported stay intact.

### Match a WoW combat log to a recording

1. Open the imported recording in **Clip** and pause on a kill or moment you recognize.
2. Choose **Sync WoW log** (**Ctrl+G**) and pick a `.txt` combat log (up to 64 MiB).
3. Click **Match** beside the matching event.
4. To fine-tune a synced log later, pause on the matching frame and click **Align to frame**
   at the bottom of **Moments**, or click **Detach** to remove the log and trim by hand.

Pépite keeps parsed events with its local copy and omits party rosters and raw log lines.
To test with synthetic data on any recording at least 16 seconds long, use
[tests/fixtures/wow-v22.txt](tests/fixtures/wow-v22.txt) and match Ash at 2.5 seconds.

## Find a play across recordings

In **Library**, choose **Find a play** (or press **Ctrl+Shift+F**). Pick a play type and fill in
any details you remember (use **Tab** to move across fields), then choose **Find plays** or press **Enter**.
Pépite searches local WoW combat logs and [synced imports](#match-a-wow-combat-log-to-a-recording).

| To find | Choose | Add |
|---|---|---|
| A double kill in Arathi Basin | Double kill | Zone `AB` |
| A flag run with Skull of Impending Doom | Flag carry | Zone `WSG` and Item or spell `Skull` |
| Interrupts of Holy Light | Interrupt | Interrupted spell `Holy Light` |
| Deaths during a boss fight | Death | Boss name |

Finder counts killing blows on different players with up to 10 seconds between each kill, and
recognizes Skull of Impending Doom by its logged spell (`Flee`). Click a result (or press **Enter**)
to open the suggested cut in **Clip** with up to 15 seconds of setup and 5 seconds after the play.

## Library, Clip, and Studio

Use **Ctrl+1** for **Library**, **Ctrl+2** for **Clip**, and **Ctrl+3** for **Studio**.
Switching modes pauses playback while keeping picks, unfinished trims, and undo history in memory.

### Library

- **Saved clips**: Browse with **↑** / **↓**, play with **Space**, search with **Ctrl+F**.
  Press **A** or click **+** to add clips to the montage strip in playback order, drag to reorder,
  then press **Enter** or choose **Open in Studio** (or **Add to project**). Choose **Reopen cut**
  to jump back to a saved clip's source recording.
- **Recordings**: Browse live, kept, and imported sessions in card or list view. **Last 30s**
  (**Alt+F10** inside the window) marks the last 30 seconds of the latest recording.
- **Projects**: Reopen any Montage, Highlight, or Short project in Studio (**Ctrl+O** opens the most recent).
- **Find a play**: Filter WoW recordings by play type, zone, opponent, spell/item, boss, and date.

### Clip

- **Game timeline**: Starts with the whole part in view. Scroll to zoom at the pointer, drag to pan,
  and click markers to watch the lead-in. Hover to inspect combat activity and active zone names.
  Green bars show damage dealt and healing; pink bars show damage taken.
- **Moments**: Filter by event kind, step with **N** / **Shift+N**, press **C** or click **Clip**
  beside a moment to mark its range, and use **Return to cut** to jump back to your trim.
- **Video trim**: Drag the gold handles or press **I** and **O**; **B** marks the last 30 seconds;
  **Z** toggles zoom; **Ctrl+Z** undoes a trim.
- **Live & retention**: While recording, use **Tag** and **Split** in the top bar. Choose **Keep range**
  to protect a range from rotation, or **Unkeep** to release a kept session.
- **Export**: Choose **E** (**Exact cut**, re-encoded H.264/AAC) or **F** (**Fast copy**, stream-copied
  at keyframes). Press **P** to preview and **Ctrl+Enter** to export. Press **S** to reveal the saved MP4
  in your file manager (requires `gdbus` and an `org.freedesktop.FileManager1` file manager).

### Read the gameplay behind a clip

When Pépite can match WoW gameplay to an exported clip, it writes `<clip>.pepite.json` beside the
MP4 and `<clip>.json` inbox entry. Times follow the saved MP4, including any Fast copy lead-in.
The [optional WoW addon](docs/wow-addon.md) adds in-game tags, duel outcomes, flag captures, and
scoreboard stats. After `/reload` or logout, run `pepite retag --gameplay` to refresh earlier
companions without overwriting hand-edited files. See [docs/clip-format/README.md](docs/clip-format/README.md).

### Studio

1. Open saved clips into a new or existing project from **Library**.
2. Drag cuts on the timeline (or use **Alt+←** / **Alt+→**) to reorder, **Ctrl+D** to duplicate
   with independent trims, **I** / **O** or the **Cut** handles to trim, **Delete** to remove,
   and **Ctrl+Z** / **Ctrl+Y** to undo/redo.
3. Click the title (**F2**) to rename, **Ctrl+S** to save, and **Ctrl+Enter** to render a local
   1080p30 H.264/AAC MP4 to `studio/<project-id>/renders/`.
4. Under **Brief**, pick **Montage**, **Highlight**, or **Short**, write editing instructions, and
   choose **Review prompt**. For WoW clips with `.pepite.json` companions, Studio automatically
   includes a concise gameplay summary for each cut and the path to the full companion file.
5. Choose **Copy prompt** to copy and record the version, or **Send to T3** to dispatch directly
   when `PEPITE_T3_PROJECT` is configured.
6. Under **Versions**, open or copy paths for local renders and agent renders, and review handoff history.

### Send a brief to T3 Code

Install the `t3` CLI and set `PEPITE_T3_PROJECT` to an editing project's absolute path or ID before
starting the `pepite` service. Choose **Review prompt**, then **Send to T3**. Later revisions for
the same project target reuse the existing thread.

## Set up background recording (Linux)

Background recording requires Hyprland and a systemd user session. On Arch Linux:

```bash
sudo pacman -S --needed libnotify
yay -S gpu-screen-recorder      # AUR
mkdir -p ~/Videos/wow-sessions
```

Add these lines to your Hyprland config (use `/usr/bin/pepite` for the Arch package):

```ini
env = PEPITE_DIR,/home/YOU/Videos/wow-sessions
env = PEPITE_WOW,/path/to/World of Warcraft

exec-once = ~/.local/bin/pepite autostart

bind = ALT, F10, exec, ~/.local/bin/pepite open
bind = ALT, F11, exec, ~/.local/bin/pepite split
bind = ALT, F12, exec, ~/.local/bin/pepite tag
```

<details>
<summary>Experimental Counter-Strike 2 support</summary>

Pépite can collect CS2 maps, rounds, kills, deaths, and bomb events while recording.
Run `pepite setup cs2` once, then restart CS2. If Steam library discovery misses CS2,
set `PEPITE_CS2` to the `Counter-Strike Global Offensive` folder and run setup again.

</details>

## Settings

All settings are optional environment variables passed to both background services:

| Variable | Default | What |
| --- | --- | --- |
| `PEPITE_DIR` | `~/Videos/wow-sessions` | Recording folder (uses `/mnt/storage/wow-sessions` if present) |
| `PEPITE_INBOX` | `~/Videos/pepite` | Exported clips, imports, and Studio projects |
| `PEPITE_T3_PROJECT` | unset | Optional T3 Code project path or ID for direct handoff |
| `PEPITE_WOW` | Steam/Proton prefix path | WoW install folder for combat logs and addon saves |
| `PEPITE_CAP_GB` | `120` | Delete oldest unkept sessions past this size |
| `PEPITE_PROC` | `Wow.exe` | WoW process name that starts a recording |
| `PEPITE_AUDIO` | `World of Warcraft` | PipeWire application whose sound is recorded for WoW |
| `PEPITE_CS2` | discovered via Steam | CS2 install folder for `pepite setup cs2` |
| `PEPITE_CS2_PORT` | `8766` | Loopback port for CS2 Game State Integration POSTs |
| `PEPITE_CS2_PROC` | `cs2` | CS2 process name that starts a recording |
| `PEPITE_PORT` | `8765` | Local API service port |
| `PEPITE_HOST` | (any) | Only autostart on the machine with this hostname |
| `GSR_MONITOR` | `DP-3` if present, else focused | Monitor to record (`hyprctl monitors`) |

Logs: `journalctl --user -u pepite-recorder -u pepite -f`.

## Working on it

See [CONTRIBUTING.md](CONTRIBUTING.md) for sample sessions and Arch packaging.

```bash
(cd native && cargo test --locked && cargo build --locked)
PEPITE_DESKTOP="$PWD/native/target/debug/pepite-desktop" uv run pytest -q
```

```
native/src/
  main.rs           window lifecycle, per-recording drafts and clip commands
  library.rs        mode changes, playback, Finder state, ordered picks and projects
  ingest.rs         file picker, drop handling and combat log sync/adjust/detach
  ui.rs             GPUI controls, live Tag/Split, dynamic moment filters and video ruler
  ui/library.rs     Library navigation, gallery and projects
  ui/library/       saved clip review, recording cards and Finder view
  ui/overview.rs    game timeline, combat activity, zone readout and moment markers
  cut.rs            in and out marks, trim handles and zoom
  desk.rs           local service API client and montage playback URLs
  desk/ingest.rs    recording and combat log upload/sync endpoints
  montage.rs        ordered source ranges, selection and undo history
  studio.rs         project editing, format/brief/handoff and sequence playback
  studio/view.rs    GPUI sequence, trim controls, brief/T3 handoff and versions/history
  player.rs         libmpv playback on a worker thread
src/pepite/
  cli.py            the pepite command: hotkeys, autostart, desktop launch and services
  sample.py         synthetic WoW recording and private server for `pepite desktop --sample`
  config.py         environment settings
  imports.py        local copies of MP4 and MKV recordings
  store.py          sessions folder: pieces, parts, splits, tags, pruning
  clock.py          time bases: wall clock, session, part, clip
  recorder.py       starts and stops gpu-screen-recorder with the game
  timeline.py       game events aligned with a recording
  export.py         clip export, event timing and inbox metadata
  gameplay.py       local .pepite.json clip companions
  studio.py         project files, renders and version discovery
  montage.py        source checks and FFmpeg montage export
  handoff.py        edit prompts, handoff history and optional T3 dispatch
  desk.py           application operations backing the local HTTP API
  server.py         headless local HTTP API and media server
  ffmpeg.py         duration, frame extraction and cuts
  games/            game registry (WoW combat log/addon/Finder, CS2 GSI)
tests/
```

## License

Pépite's own code is available under the [MIT License](LICENSE).
Third-party dependencies retain their own licenses.
