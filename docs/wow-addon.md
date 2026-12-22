# Pépite addon for WoW Forever

**Proposal, 18 December 2026.** No addon has shipped. Pépite already
[records WoW, tags moments, and reads combat logs](../README.md#set-up-background-recording).

The best clip of the night might be the time you blinked past a warrior and
watched him run off a cliff. The log can tell you when you cast Blink. You
know why it was funny. The addon should help you mark that play without
leaving the game and find it later without watching a whole session.

## One optional install

> Install the Pépite addon for in-game tags and battleground history.

That's the setup we want to offer. Maintaining our own addon and data format
means players can skip Nova Instance Tracker and other dependencies.
Recording, desktop tags, and combat log analysis would still work on their own.

The desktop app could also offer **Install WoW addon** once it finds the game.
The [recorder](../src/pepite/recorder.py) already looks for `Wow.exe`. On the
Steam Proton installation we checked, the process's working directory pointed
straight to `_forever_`. It contained `Logs`, `Interface/AddOns`, and `WTF`.
The executable path pointed to Wine.

An explicit `PEPITE_WOW` setting takes priority. Otherwise, Pépite could check
the running game's folder and remember it. If discovery fails or several
installs match, the player can pick a folder. The app should distinguish
**Addon installed** from **Data received** and explain when to use `/reload`.

## Two ways to tag a play

- **Alt+F12** stays immediate. The desktop app [saves the time](../src/pepite/desk.py)
  in the live recording. When addon data arrives, Pépite could show the battleground,
  score, and nearby objective changes around that tag.
- **A WoW key binding** could mark a play without opening a menu. Optional
  bindings for **Funny** or **Outplay** could capture why it mattered.
  A command such as `/pepite tag bridge bait` could add a named tag.
  The first trial needs to check which bindings work during combat.

In Clipper, a player could filter for **My tags**, find **Funny**, and replay
the lead-in. An interrupt or a base assault nearby would give the tag context.
Only the player creates a personal tag. Game events have their own markers.

### When a tag reaches the timeline

WoW's [addon sandbox](https://www.better-addons.com/security/) prevents an
addon from calling Pépite's local HTTP service. WoW normally writes
[SavedVariables](https://warcraft.wiki.gg/wiki/Saving_variables_between_game_sessions)
on a UI reload or logout. An in-game confirmation can acknowledge a tag,
but the addon cannot confirm that Pépite recorded video. A crash before
the next save can lose the tag.

Each addon tag needs a stable ID, the time the player marked the play, and an optional
label. Pépite would use the [recording clock](../src/pepite/clock.py) to place
it in the right session and part, even after a split. Reading the same save
twice must leave one marker. If no recording matches, leave the tag unmatched.
Keep labels local by default and exclude chat and party rosters.

## What belongs on the timeline

| Source | What the player could find |
|---|---|
| Combat log | Flag carries, interrupts, dispels, and sequences of spells involving a particular opponent. |
| Addon | Match results, personal scoreboard stats, score changes, and base assaults or defenses. Duel results are another possibility. |
| Player | A tiny PvP interaction, a joke, a mistake, or a play worth reviewing. |

For example, the addon could mark when Blacksmith came under attack and when
the team defended it. Pépite could show the interrupts and kills between those
events and offer the whole defense as an editable cut. A team defense alone
doesn't establish who made the play.

Forever [restricts combat log events for addons](https://raw.githubusercontent.com/Gethe/wow-ui-source/forever/Interface/AddOns/Blizzard_APIDocumentationGenerated/CombatLogDocumentation.lua).
The desktop [combat log parser](../src/pepite/games/wow/parse.py) can still read
the file. The addon could offer automatic combat logging and report its status.
[Battleground Map Forever](https://www.curseforge.com/wow/addons/battleground-map-forever)
shows which objectives other addons can track. Pépite still needs its own
in-game checks.

## What the addon could save

The [clip format draft](clip-format/README.md) needs just a few facts from the
addon. In a local duel the video showed the winner before the last Pyroblast
landed. In Warsong Gulch the log showed a flag carry and the video showed a
score change. Nova supplied the match result, but never named the scorer.

Here is a proposed save for a fictional duel. The desktop app would turn the
second record into a `duel_win` event after matching the clock to the recording.

```lua
{ id = "run7", server_s = 1797800000, player = "Ember", zone = "Durotar",
  events = {
    { id = 1, elapsed_ms = 9000, type = "tag", label = "reflect" },
    { id = 2, elapsed_ms = 18000, type = "duel_win", actor = "Ember", target = "Ash" }
  }
}
```

Start a new run at each clock anchor. Keep the run ID unique across reloads
and deduplicate by run and event ID. A whole-second server clock limits
precision even with millisecond offsets. Check alignment against the footage.
Leave uncertain matches unplaced.

Try a duel announcement and a flag capture first. Extract named participants
from the game announcement and discard the message. If only the team score
is available, save `score_change`. Keep match results and personal totals
separate from timed events. Test what Forever actually exposes before making
any of these fields mandatory.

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

## What to validate first

The first addon trial should follow one tagged play through a reload into
both editors. Check the marker against the video, repeat the import, and try
two tags close together. Test folder discovery with other launchers, too.

Separately, flag carries and spell searches can start with existing logs.
Low-health escapes, comebacks, and other suggested highlights need player
review. The project owner should try them on familiar footage and flag missed
plays and false positives before any ranking becomes a default. A good test
includes a funny moment with no kill and a routine multikill nobody wants to save.
