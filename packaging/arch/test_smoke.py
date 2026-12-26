import unittest
from pathlib import Path
from unittest.mock import patch

from smoke import xvfb


class DisplayTests(unittest.TestCase):
    def test_skip_busy_display_and_verify_new_owner(self):
        # Display 200 is in use. A second worker wins the race for 201.
        with (patch.object(Path, "exists", autospec=True, side_effect=lambda p: p.name == ".X200-lock"),
              patch.object(Path, "read_text", return_value="1234"),
              patch("smoke.socket.socket") as socket,
              patch("smoke.running") as run):
            server = run.return_value.__enter__.return_value
            server.pid = 1234
            server.returncode = None

            def poll():
                server.returncode = 1 if run.call_args.args[1] == ":201" else None
                return server.returncode

            server.poll.side_effect = poll
            with xvfb() as display:
                self.assertEqual(display, ":202")
            self.assertEqual([call.args[1] for call in run.call_args_list], [":201", ":202"])
            socket.return_value.__enter__.return_value.connect.assert_called_once_with("/tmp/.X11-unix/X202")
