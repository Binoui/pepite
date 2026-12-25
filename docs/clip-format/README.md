# Pépite clip format 0.2

Pépite writes `duel.pepite.json` beside `duel.mp4` when it can match gameplay
to the video. The [exporter](../../native/src/core/export.rs) still writes
`duel.json` for the inbox. Version 0.2 is provisional.

## What an editor sees

Run `pepite read` on the synthetic [duel](duel.pepite.json) or
[flag run](carry.pepite.json). It needs no game files or video.

```sh
pepite read docs/clip-format/duel.pepite.json
```

```text
Ember · Durotar · 12.00s
0.50–11.50s  The reflected Pyroblast that saved me  (editor)
    1.20s  Ash reflects your Pyroblast.  [log]
    6.00s  Your Pyroblast burn breaks Ash’s Polymorph.  [log]
   10.00s  You win the duel.  [addon]
   10.60s  The big crit appears after the win.  [screen]
```

The examples include suggested plays. Automatic exports leave those choices
to the editor. Without plays the reader prints a short list of recorded facts,
including interrupts, reflects and flag carries. The bracket names the source
of each timestamp. Open the video there to check the cut.

## Refresh an earlier clip

The inbox file `duel.json` lists moments and tags from the marked range
`[start, end)`. An event on a shared cut belongs to the second clip. Its
`t` is measured from MP4 time zero, including any Fast copy offset. The
gameplay companion `duel.pepite.json` covers the whole saved video, including
extra footage before or after the marks.

Run `pepite retag` to fill in missing inbox event lists. It leaves existing
lists unchanged.

Run `pepite retag --gameplay` after a UI reload or logout to include newly
saved addon events. It also creates missing companions for older clips.
Keep the recording, the original inbox JSON and the matching combat log.
For imported video, sync the log again if you paired it before version 0.2.
Pépite uses the saved sync for imports and reads addon data only for local
recordings.

The command skips clips with unknown Fast copy offsets. It keeps existing
companions when earlier evidence is unavailable. It checks `generated_sha256`
before replacing a file, so edits to the JSON prevent automatic updates.
Keep a separate copy of your edits if you want to regenerate a companion.

## What the JSON keeps

| Field | Meaning |
|---|---|
| `media` | MP4 filename and duration from timestamp zero, including any leading padding. Frame rate and dimensions are optional. |
| `origin` | Optional local recording ID and the session second at which the MP4 starts. |
| `player`, `context` | Whose screen we see, player aliases, map and activity. Optional `match` totals cover the whole game. |
| `sources` | What each source actually covered. An omitted event may simply be outside that scope. |
| `events` | Observations at `t`. A cast, its impact and a number visible on screen can have different times. |
| `states` | Intervals such as a flag carry or Polymorph, with optional changes like a shield refresh. |
| `links` | Optional relationships between records. A recorded link cites its evidence in `via`. Mark a reconstruction as `inferred`. |
| `plays` | Optional suggested ranges. Each beat points to an event or state ID. Search still works with no suggestions. |

Use seconds from MP4 time zero. Include the start of a range and exclude its
end. Keep events in time order and preserve source order on ties. A video
observation records a frame someone checked. The effect may have appeared earlier.

Give each event and state a unique ID within the clip. Keep IDs stable when
adding evidence. A beat uses the event time or the state start. Each `actor`
and `target` names a key in `context.players`. Omit unknowns. Keep chat, account
IDs, full rosters and local paths out of the file.
An unchanged buff that spans the whole clip can come from an earlier group.
Pépite keeps the effect on you and omits the caster if they appear in no
event. It leaves out buffs on absent players.

## What search can claim

- **“Where did I use Skull with the flag?”** Look up Skull of Impending Doom
  in `context.items`. Its spell ID is 5024. Find the player’s `cast_success`
  for that ID inside their `flag_carry`. The log calls the spell Flee.
- **“Show the whole run.”** In the flag example, the carry starts before
  the clip. It has `start: 0`, `active_before_clip: true` and `prior_seconds: 2.1`.
  The pickup is at session second 57.9 (60 − 2.1). If the lead-in is unknown,
  omit `prior_seconds`. If no removal was observed, set `open_at_end: true`
  and end the interval at the clip boundary.
- **“Did I score?”** A flag aura ending near a team `score_change` makes a
  candidate. Only emit `flag_capture` when a source names the scorer. A match
  win alone says nothing about the carrier.
- **“Did I get two kills?”** Count distinct victims of `killing_blow` events
  credited to the player in the requested window. Honor kills and whole-match
  totals cannot establish a double kill.

Try the Skull search on both examples. It reads only the item list, casts
and carries. It should return `carry.mp4` at 12 seconds.

```sh
jq -c '
  .player as $me
  | (.context.items[]? | select(.name == "Skull of Impending Doom")) as $item
  | (.states[] | select(.type == "flag_carry" and .actor == $me)) as $run
  | .media.file as $file
  | .events[]
  | select(.type == "cast_success" and .actor == $me and .spell_id == $item.spell_id)
  | select($run.start <= .t and .t < $run.end)
  | {file: $file, t}
' docs/clip-format/*.pepite.json
```

## Mapping a clip back to a recording

For existing exports, `origin.start = session_time - offset`. Fast copy can
put MP4 time zero just before the first recorded frame. In that case the
origin is negative. Event times still start at zero. Add the event's `t` to
the origin to get its recording time. Drop `origin` when sharing. The [schema](schema.json)
checks structure. The reader also checks references, intervals and ordering.
Neither can verify an editor's interpretation.

See the [optional addon](../wow-addon.md#what-the-addon-saves) for the save format and clock limits.
