# Pépite

Pépite is a pure-Rust World of Warcraft clip editor and background recorder built with GPUI and libmpv.
Find a play across recordings, cut clips with synchronized combat timelines, and arrange or hand off edits in Studio.
You can [open your own recording](#open-a-recording) or [try a sample](#try-a-sample) without WoW or a recorder.

- **Single native stack**: `pepite-desktop` (GPUI + libmpv) and `pepite` (CLI + Linux background recorder) run
  directly on your local folders — no Python runtime, no web server, and no background daemon required for editing.
- **Cross-platform editor**: GPUI + libmpv support Linux, macOS, and Windows for importing recordings, syncing WoW
  combat logs, cutting clips, running Finder, and editing/rendering in Studio.
- **Background recording (Linux)**: `gpu-screen-recorder` captures the screen and game audio in 6 s HLS pieces while a
  supported game runs, rotating oldest unkept sessions past a size cap (120 GB by default).
- **Keep & hotkeys**: Keep any range of a session as a hardlinked session that rotation never deletes until you choose
  **Unkeep**. **Alt+F10** opens Pépite, **Alt+F12** tags a live moment, **Alt+F11** splits a live session into a new part.
- **Combat timelines & gameplay companions**: Exported WoW clips get inbox metadata (`.json`) and rich gameplay
  timelines (`.pepite.json`) beside the MP4.

## Install

Pépite releases are **source-only** while [binary distribution is under review](https://github.com/Binoui/pepite/issues/11).
On **Arch Linux x86_64**, [build and install locally](packaging/arch/INSTALL.md) with the supplied
`PKGBUILD` to get both commands and an application menu entry.
You can also [prepare the Arch bundle](CONTRIBUTING.md#build-the-arch-package) from a Git checkout.

### Build from source

Install Rust via `rustup` (`native/rust-toolchain.toml` pins the toolchain), FFmpeg with `ffprobe`, `libx264`, and AAC
support, and `libmpv`.

On **Arch Linux**:

```bash
sudo pacman -S --needed ffmpeg rustup clang pkgconf mpv libxcb libxkbcommon libxkbcommon-x11 vulkan-icd-loader
```

On **macOS** (Homebrew):

```bash
brew install ffmpeg mpv pkgconf
```

On **Windows**: install `ffmpeg` and `mpv` (with `libmpv` development libraries on your library path) alongside the
MSVC Rust toolchain.

From a checkout, build and launch Pépite:

```bash
(cd native && cargo build --release --locked)
./native/target/release/pepite open
```

To install both `pepite` and `pepite-desktop` into `~/.cargo/bin`:

```bash
(cd native && cargo install --locked --path .)
```

## First launch

Open **Pépite** from the Arch application menu, run `pepite open` or launch `pepite-desktop` directly.
An empty Library offers three ways to get started.

- **Open recording** (**Ctrl+I**) copies an MP4 or MKV into your Library. You can also drop the file onto the window.
- **Try a sample** (**S**) opens a separate window with a ten-second cut ready to preview.
- **Set up recording** (**C**) shows your recording folder, missing tools and commands to copy.
  Press **Esc** to go back. Capture starts only when you run a recorder command or configure autostart.

Editing works without WoW, Hyprland or a systemd user session. If the Library reports a missing media tool
or an unwritable folder, install FFmpeg with `ffprobe` or correct the indicated path. Reopen Pépite after
changing environment variables.

## Try a sample

Choose **Try a sample** in the empty Library. Press **P** to preview and **Ctrl+Enter** to export.
To open the sample Library at any time, run

```bash
pepite desktop --sample
```

The command generates a short video and a synthetic WoW combat log. Press **Ctrl+2** to
open **Clip**, then choose **Clip** beside the double kill. Press **P** to preview
the cut and **Ctrl+Enter** to export it.
The MP4 and JSON stay in the `sample` folder under your export folder, normally
`~/Videos/pepite/sample`. Run the sample command again to see those clips in its Library.
Closing the window removes the temporary recording and log.

## Open a recording

1. Run `pepite open` (or `pepite-desktop`).
2. Choose **Import** (**Ctrl+I**) or drop one MP4 or MKV onto the window. Use H.264 video
   with either no audio or one AAC track. Pépite copies MP4s and remuxes MKVs to MP4
   without re-encoding.
3. Press **I** at the start of the play and **O** at the end. Press **P** to preview,
   then press **Ctrl+Enter** or choose **Export clip**. You can trim with or without a combat log.

Moving or renaming the original is fine once the import finishes. Keep a backup outside
the recorder folder, especially when using older versions that rotate timestamped MP4s.

### Restore a missing recording

If Pépite's local `video.mp4` goes missing, open **Library → Recordings**, find the
**Missing** entry and choose **Relink**. Select the original MP4 or MKV, or the moved
local MP4. Pépite restores a copy under the same recording ID and keeps its label,
WoW sync, exported clips and Studio projects. **Import** always creates a separate entry,
even for files with the same name.

Pépite checks the file contents against a checksum saved at import. Older imports
have no checksum. Confirm that you chose the same recording before reusing the saved
timing. Relink needs the import's metadata folder to still exist.

Copies use extra space under `PEPITE_INBOX/.imports`, outside the recorder's size cap.
For an MKV, allow twice the file size during import. Pépite removes the temporary MKV
after it creates the MP4. To free that space, switch **Recordings** to list view and choose **Remove**.
Your original and any clips you exported stay intact. Even timestamped MP4s in
`PEPITE_DIR` are outside [automatic rotation](#what-the-recorder-can-delete).

### Match a WoW combat log to a recording

1. Open the imported recording in **Clip** and pause on a kill or moment you recognize.
2. Choose **Sync WoW log** (**Ctrl+G**) and pick a `.txt` combat log (up to 64 MiB).
3. Click **Match** beside the matching event.
4. Check another event near the end of the video. If every marker is early or late by
   the same amount, pause on the **original** event and click **Align to frame** at the
   bottom of **Moments**. Use **Detach** to choose a different event or trim by hand.

One match shifts all events together. It cannot correct drift or a gap in the video.
Pépite keeps parsed events, including player names, with its local copy. It omits party
rosters and raw log lines. See [WoW sync checks](docs/wow-sync.md) for tested formats,
recovery steps and how to verify the timing of an export.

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
  in your file manager (`gdbus` on Linux, Finder on macOS, Explorer on Windows).

### Read the gameplay behind a clip

When Pépite can match WoW gameplay to an exported clip, it writes `<clip>.pepite.json` beside the
MP4 and `<clip>.json` inbox entry. Times follow the saved MP4, including any Fast copy lead-in.
Run `pepite read <clip>.pepite.json` to validate and inspect a companion file.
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

Install the `t3` CLI and set `PEPITE_T3_PROJECT` to an editing project's absolute path or ID in your
environment before launching Pépite. Choose **Review prompt**, then **Send to T3**. Later revisions for
the same project target reuse the existing thread.

## Set up background recording (Linux)

Background recording requires Hyprland and a systemd user session. On Arch Linux:

```bash
sudo pacman -S --needed libnotify
yay -S gpu-screen-recorder      # AUR
mkdir -p ~/Videos/wow-sessions
```

Add these lines to your Hyprland config (use `/usr/bin/pepite` for the Arch package, or `~/.cargo/bin/pepite`
if installed with Cargo):

```ini
env = PEPITE_DIR,/home/YOU/Videos/wow-sessions
env = PEPITE_WOW,/path/to/World of Warcraft

exec-once = /usr/bin/pepite autostart

bind = ALT, F10, exec, /usr/bin/pepite open
bind = ALT, F11, exec, /usr/bin/pepite split
bind = ALT, F12, exec, /usr/bin/pepite tag
```

### What the recorder can delete

Pépite marks new HLS recordings and saved ranges with a hidden `.pepite-session` file.
When they exceed `PEPITE_CAP_GB` together, the recorder deletes the oldest eligible
recordings first. Live and kept recordings count toward the cap and stay protected.
**Unkeep** makes a saved range eligible for rotation again.

Standalone files, imports and older recordings without the marker stay outside the cap.
You can still open older recordings. Manage their disk space yourself after upgrading.
Pépite also skips rotation for folders containing unrecognized files or symbolic links.
Use a dedicated recording folder and keep backups elsewhere.

<details>
<summary>Experimental Counter-Strike 2 support</summary>

Pépite can collect CS2 maps, rounds, kills, deaths, and bomb events while recording.
Run `pepite setup cs2` once, then restart CS2. If Steam library discovery misses CS2,
set `PEPITE_CS2` to the `Counter-Strike Global Offensive` folder and run setup again.

</details>

## Settings

All settings are optional environment variables:

| Variable | Default | What |
| --- | --- | --- |
| `PEPITE_DIR` | `~/Videos/wow-sessions` | Recording folder (uses `/mnt/storage/wow-sessions` if present) |
| `PEPITE_INBOX` | `~/Videos/pepite` | Exported clips, imports, and Studio projects |
| `PEPITE_T3_PROJECT` | unset | Optional T3 Code project path or ID for direct handoff |
| `PEPITE_WOW` | OS default WoW folder | WoW install folder for combat logs and addon saves |
| `PEPITE_CAP_GB` | `120` | Size cap for [recorder-managed sessions](#what-the-recorder-can-delete) |
| `PEPITE_PROC` | `Wow.exe` | WoW process name that starts a recording |
| `PEPITE_AUDIO` | `World of Warcraft` | PipeWire application whose sound is recorded for WoW |
| `PEPITE_CS2` | discovered via Steam | CS2 install folder for `pepite setup cs2` |
| `PEPITE_CS2_PORT` | `8766` | Loopback port for CS2 Game State Integration POSTs |
| `PEPITE_CS2_PROC` | `cs2` | CS2 process name that starts a recording |
| `PEPITE_HOST` | (any) | Only autostart on the machine with this hostname |
| `GSR_MONITOR` | `DP-3` if present, else focused | Monitor to record (`hyprctl monitors`) |

Recorder logs: `journalctl --user -u pepite-recorder -f`.

## Working on it

See [CONTRIBUTING.md](CONTRIBUTING.md) for sample sessions, testing, and Arch packaging.

```bash
(cd native && cargo fmt --check && cargo test --release --locked && cargo build --release --locked)
PEPITE_DESKTOP="$PWD/native/target/release/pepite-desktop" python3 tests/test_native.py
```

```
native/src/
  lib.rs            pepite_core library root
  bin/pepite.rs     pepite CLI (open, desktop --sample, tag, split, retag, read, watch, autostart, setup cs2)
  main.rs           pepite-desktop GPUI window lifecycle, drafts, and clip commands
  desk.rs           in-process bridge between GPUI views and pepite_core::core::Desk
  desk/ingest.rs    recording import and combat log sync/adjust/detach
  library.rs        mode changes, playback, Finder state, ordered picks, and projects
  ingest.rs         file picker, drop handling, and combat log sync UI
  ui.rs             GPUI controls, live Tag/Split, dynamic moment filters, and video ruler
  ui/library.rs     Library navigation, gallery, and projects
  ui/library/       saved clip review, recording cards, and Finder view
  ui/overview.rs    game timeline, combat activity, zone readout, and moment markers
  cut.rs            in and out marks, trim handles, and zoom
  montage.rs        ordered source ranges, selection, and undo history
  studio.rs         project editing, format/brief/handoff, and sequence playback
  studio/view.rs    GPUI sequence, trim controls, brief/T3 handoff, and versions/history
  player.rs         libmpv playback on a worker thread
  core/
    mod.rs          Desk facade over store, inbox, imports, studio, handoff, and timelines
    config.rs       cross-platform environment settings
    store.rs        sessions folder: HLS pieces, parts, splits, tags, keep/unkeep, pruning
    clock.rs        time bases: wall clock, session, part, clip (with clock-jump detection)
    ffmpeg.rs       duration, frame extraction, Fast copy span probing, and Exact/Fast cuts
    imports.rs      local copies of MP4/MKV recordings and sync.json persistence
    export.rs       clip export, sidecar metadata, posters, retag, and cross-platform reveal
    gameplay.rs     .pepite.json companion publisher and SHA-256 tamper protection
    clip_format.rs  clip format 0.2 validator, reader, and prompt summaries
    montage.rs      source checks and 1080p30 FFmpeg montage concat encoding
    studio.rs       project files, optimistic revisions, renders, and version discovery
    handoff.rs      edit prompts, handoff history, and optional T3 CLI dispatch
    sample.rs       synthetic WoW sample generator for `pepite desktop --sample`
    recorder.rs     Linux background recorder (`gpu-screen-recorder` + `/proc` + Hyprland)
    games/
      mod.rs        Timelines orchestrator and session summaries
      wow/          WoW combat log parser, SavedVariables addon enricher, Finder, and sync snapshots
      cs2/          CS2 timeline builder, GSI HTTP collector, and Steam library setup
native/tests/       Rust integration tests (core, Lua 5.1 addon round-trip, CS2 GSI, CLI, recorder)
tests/              Xvfb GPUI window tests (`test_native.py`), Lua harness, and fixtures
```

## License

Pépite's own code is available under the [MIT License](LICENSE).
Third-party dependencies retain their own licenses.
