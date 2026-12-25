# Pépite addon for WoW Forever

Mark a play in game and add duel results or battleground context to a
[clip timeline](clip-format/README.md). The addon is optional. Pépite can
read combat events, spells and flag carries from existing logs without it.

## Install and try it

1. Copy the [Pepite folder](../addon/Pepite) into
   `_forever_/Interface/AddOns/`. If you have the ZIP, extract it there.
   Check that `Pepite/Pepite.toc` sits directly under `AddOns`.
2. Start Forever and enable **Pépite** in AddOns. This build targets
   Forever 1.60.1 (interface 16001). It has a simulated client test and
   still needs an in-game trial.
3. While recording, use `/pepite tag bridge bait` or assign **Tag a play**
   in Key Bindings. The confirmation means WoW accepted the tag. Pépite's
   desktop **Alt+F12** shortcut still marks the recording immediately.
4. Type `/reload` when convenient or log out. WoW writes the addon's
   [SavedVariables](https://warcraft.wiki.gg/wiki/Saving_variables_between_game_sessions)
   then. A crash before the save can lose recent tags.
5. Export a WoW clip covering the tag. For clips you already exported,
   run `pepite retag --gameplay`. Check the resulting `.pepite.json`
   beside the MP4. A second refresh should leave that file unchanged.

Pépite reads `WTF/Account/*/SavedVariables/Pepite.lua` under the game
folder containing the selected Logs directory. Set `PEPITE_WOW` to
your `_forever_` folder if you have multiple installations. Imported
recordings use only their paired logs.

## What appears in the clip

| Observation | Evidence |
|---|---|
| `tag` | Time and player. The optional label stays in the local WoW save. |
| `duel_win` | A localized game announcement involving you. The actor won and the target lost. |
| `flag_capture` | An English or French Warsong Gulch announcement names the carrier and flag. |
| `score_change` | A recognized Warsong Gulch score widget showed an increase. The scorer remains unknown. |
| `context.match` | One overlapping battleground with a known outcome. Personal killing blows, deaths, honorable kills, damage and healing appear when available. |

A flag aura ending can mean a drop or a capture. A duel can end at 1 HP.
The desktop keeps these log facts separate from the addon's announcements.
The addon discards announcement text and stores no chat, GUIDs or rosters.
Names of participants in a play appear in the clip. Review the file before
sharing it.

## What the addon saves

The account history holds the latest 2,048 records. Here is a fictional
tag followed by a duel result.

```lua
PepiteRun = 1
PepiteEvents = {
    "1|1797800000|1|1|125|Ember|1|Durotar|tag|reflect",
    "1|1797800000|1|2|1500|Ember|1|Durotar|duel_win|Ember|Ash",
}
```

Fields are version, epoch seconds at login, run, sequence, elapsed
milliseconds, player, map ID, zone, event kind and its values. Reserved
characters use percent escapes. The [desktop reader](../native/src/core/games/wow/addon.rs)
reads strings without evaluating Lua. It matches time, player and map when
known and skips ambiguous saves. A reload starts a new run and limits
match coverage to time observed since the reload.

## How tag timing works

The addon reads the PC clock at login and falls back to server time if
needed. It measures elapsed time with `GetTimePreciseSec()`. On clients
without that clock, it waits for a new frame before it uses `GetTime()`.
You can tag immediately. During the first few seconds, the addon watches
for two frames on either side of a whole second. It uses them to refine
the timestamps of this run, including any tags you already made.

Pépite compares each WoW recording segment's file time with its end time
in the video. A sustained shift can indicate a PC clock adjustment. Pépite
uses the recorded times to align combat events and desktop markers.
For addon records, it locates the login in the video and adds elapsed time.
A clock adjustment during the fight therefore counts only once.

Check the footage before a precise cut. The exact instant of a clock
change within a segment is unknown. A sustained disk delay can resemble
a clock change. Older addon saves lack the reading needed to correct a
stale login clock. Refreshing a clip cannot recover that missing reading.

## Check the integration

From the repository root, run `(cd native && cargo test --release --locked --test wow_addon_lua)`.
Install `lua5.1` first so the round-trip test loads the addon, simulates a duel,
battleground and UI reload, then decodes the resulting save. See the separate
[WoW sync checks](wow-sync.md) for matching a combat log to video.

For a live trial, mark two plays close together during combat. Check both
times after a reload and refresh. Compare a duel result, a named capture
and the final scoreboard with the footage. The client may hide widgets or
scores. Missing values stay absent.

## Evidence from Forever 1.60.1

These observations come from one local installation. They establish what was
present in the files, without rating any play.

- The logs contained 116 pairs of events where the player gained and lost
  the flag aura in Warsong Gulch or Darkspear Islands.
  Of those carries, 58 exceeded the [usual 24-second cut](../README.md#clip-a-wow-moment).
  One lasted 84 seconds. Pépite could select the entire carry. A removal alone
  cannot distinguish a capture from a drop.
- All 98 battlegrounds in Nova's history matched distinct combat log entries
  by map and entry time within four seconds. Of those, 95 had a known result.
  Killing blows and deaths agreed across the six recorded Arathi Basin games
  checked. This supports matching games by time. It doesn't establish precise
  timing for individual plays.
- In one session, the EnemyProbe addon matched only 3 of 30 nearby enemy
  instant casts in the combat log. The check looked for a cast event within
  half a second. That sample is a reason to keep the log as the source for
  combat events.
