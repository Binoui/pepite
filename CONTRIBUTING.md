# Contributing to Pépite

## Try a sample recording

Install `uv`, `ffmpeg` with the `libx264` encoder, and `ffprobe`. Run these commands
from the repository root in a Linux shell. The sample uses temporary folders and
a separate port so you can leave your usual recorder running.

```sh
demo=$(mktemp -d) &&
uv run --locked python tests/demo_root.py "$demo" &&
PEPITE_DIR="$demo/sessions" PEPITE_INBOX="$demo/inbox" PEPITE_WOW="$demo/wow" \
  PEPITE_PORT=18765 PEPITE_T3_PROJECT="" uv run --locked pepite serve
```

Once the server starts, open the [sample Library](http://127.0.0.1:18765/).
If the port is busy, change it in both the command and the URL.

1. Open the WoW session at 20:00 on November 20. The sample includes a short
   clip of the double kill, so the moment already says **Already a clip**.
2. Click **Clip** beside the double kill at 29 seconds. Press **P** to preview it.
3. Choose **Export clip**. Check the MP4 and the matching JSON file in the
   temporary inbox printed by the command.

Press **Ctrl+C** in the terminal to stop the sample server. Copy any exports
you want to keep before the system clears its temporary folder.

## Report a bug

[Open a bug report](https://github.com/Binoui/pepite/issues/new?template=bug_report.md).
Include the steps, the expected result, and what you saw. For timing problems,
include the part number, event time, and cut boundaries.

Use the sample when possible. Before posting, remove player names, local paths,
and private chat from any excerpts or screenshots. Keep raw combat logs,
recordings, and authentication tokens out of public issues.

## Test a change

Run `uv run --locked pytest -q -rs` from the repository root. Check the skip
reasons. The recorder tests use a stand-in. For desktop changes, follow the
[native build and window test instructions](README.md#working-on-it).

For a bug fix, add a test that fails on the original behavior. In your pull
request, link the issue, describe what changes for players, and list the
checks you ran. Mention anything you could not test.
