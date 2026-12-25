# Checking WoW combat log timing

For an [imported recording](../README.md#match-a-wow-combat-log-to-a-recording),
Pépite uses one match between a log event and a paused frame. If the next
event happened six seconds later in the log, its marker goes six seconds
later in the video. **Align to frame** moves the original match and every
marker with it. If the error grows over time, check for dropped footage,
pauses or edits. Trim by hand where the markers drift.

## Reopening and recovery

- **Moments** shows the matched event and its saved video time. Pépite can
  reopen the recording without the original log. The local `sync.json` and
  exported [gameplay companions](clip-format/README.md) can contain names.
- If the log changes between choosing it and clicking **Match**, select it
  again. For a log still being written, choose a copy made after the fight.
- For a log over 64 MiB, make a smaller copy with the relevant
  `COMBAT_LOG_VERSION` header and the complete lines covering the recording.
  Leave the timestamps intact.
- If Pépite cannot read the saved match, choose **Sync WoW log** to pair
  again. You can still mark a manual cut with **I** and **O**. **Detach**
  removes a working match without changing existing exports.

## What has been tested

The [WoW Forever 1.60.1](wow-addon.md#evidence-from-forever-1601) recordings
and synthetic examples below use combat log version **22**, advanced logging
enabled and project ID **18**. The results apply to these recordings and
this log format.

### Recorded footage

The local check on `23f6621` compared the first decoded frame showing each
cue with its marker and the event timestamps in the inbox and gameplay JSON
files. All measured errors were below **150 ms**.

| Test | Visible cue | Largest absolute error |
|---|---|---|
| 82-second, 60 fps MP4 reopened in the desktop app | Target health fell to 1 after a killing blow | 17 ms at the late marker |
| Exact and Fast exports of that MP4 | Same cue at the first and last kills | 18.6 ms across both JSON files |
| Anonymized replay with the same 4,927 frame timestamps | Same health digits, audio removed | 33.1 ms across both JSON files |
| 2 h 25 min recorder session with a temporary split at 70 min | Player health changed to DEAD twice in each part | 71.4 ms across eight exports |

For the import, the first cue appeared at 15.994 s. The native test matched
only that kill at 16.011 s. After restart, **Mark this play** placed the
last kill at 76.211 s, compared with 76.194 s in the video. Fast copy
included 0.464 s before the requested cut in the original MP4.

The recorder check used the Rust core with the original playlist, segment
timestamps and matching log mounted read-only. Only the test copy had a
split. The four events spanned about 55 minutes. These measurements include
the time the game takes to display a health change. The recordings and logs
remain private.

### Automated examples

Both fixtures use invented names and identifiers.

| Synthetic log | Match | Expected later events in the recording |
|---|---|---|
| [Short fight](../tests/fixtures/wow-v22.txt) | Ash at 2.50 s | Ember at 8.50 s, Gale at 15.50 s |
| [Across midnight](../tests/fixtures/wow-v22-midnight.txt) | Ash at 2.00 s | Ember at 68.50 s, Gale at 119.60 s |

The [native window tests](../tests/test_native.py) generate a 122-second
video with visible flashes and two seconds between keyframes. They pair
the midnight log through the file picker, remove the original files and
restart Pépite. A separate recorder test uses a split at 60 seconds and a
600 ms PC clock adjustment. Recorder sessions use segment timestamps and
local logs. Imports have one part.

Both tests start the cut one second into the selected part. They decode
the exports and compare each flash with the event times in both JSON files
within 150 ms. In the import, the last flash falls at 118.60 s in Exact cut
and 119.60 s in Fast copy. In the second recorder part those times are
58.60 s and 59.60 s. The extra second comes from the previous keyframe.

## Checking a real recording before release

1. Use a complete recording and its matching log. Keep the originals private.
   For a shared example, replace names, realms and IDs consistently, remove
   chat and voice, and obscure identifying overlays. Preserve the log timing
   and video frame timestamps. Record the client build, log header, recording
   duration and frame rate.
2. Find an unambiguous early event and a different event near the end.
   Record the first visible frame time for each independently of Pépite's
   markers. Use the same event cue each time, such as a killing blow in
   the on-screen combat log.
3. Match only the early event. Quit Pépite, reopen the same Library entry
   and check the late marker without adjusting the match. Record the
   difference from the late frame. The target is at most **150 ms**.
4. Start between keyframes and export the late event using both modes.
   Check its first visible frame against `events[].t` in the inbox JSON
   and the matching event in the companion. For either mode, add
   `session_time - offset` to the clip time to recover the session time.
   Record each offset and error. Check a split recorder session separately
   using the full session time for the second part.
