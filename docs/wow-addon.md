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
characters use percent escapes. The [desktop reader](../src/pepite/games/wow/addon.py)
reads strings without evaluating Lua. It matches time, player and map when
known and skips ambiguous saves. The addon uses the server clock if available
and falls back to the client clock. Both report whole seconds at login.
Check the footage before choosing a cut. A reload starts a new run and
limits match coverage to time observed since the reload.

## Check the integration

From the repository root with Lua 5.1 and the Python environment installed,
run `PYTHONPATH=src .venv/bin/python tests/test_wow_addon.py`. The test
loads the addon, simulates a duel, battleground and UI reload, then decodes
the resulting save.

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
- Pépite currently treats Darkspear Islands as a dungeon. Its
  [battleground list](../src/pepite/games/wow/parse.py) omits this
  [Forever battleground](https://news.blizzard.com/en-gb/article/24307308/battle-for-the-darkspear-islands-in-world-of-warcraft-forever).
