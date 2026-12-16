import json
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

import pytest

CLI = [sys.executable, "-m", "pepite"]
LOG = '#!/bin/sh\necho "${0##*/} $*" >> "$CALLS/log"\n'
STATE = {"sessions": [], "clips": [], "projects": [], "inbox": "/clips"}


@pytest.fixture
def commands(tmp_path, fakes, monkeypatch):
    monkeypatch.setenv("PATH", str(tmp_path / "bin"))
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("PEPITE_HOST", "")
    fakes("systemctl", LOG + "exit 3\n")
    fakes("systemd-run", LOG)
    fakes("xdg-open", LOG)
    fakes("pepite-desktop", LOG)
    return fakes.calls / "log"


def failure(desk, command):
    result = subprocess.run([*CLI, command], env=desk.env(), text=True, capture_output=True, timeout=10)
    assert result.returncode != 0 and "Traceback" not in result.stderr
    return result.stderr


@pytest.mark.parametrize("command,client", [("open", "xdg-open"), ("desktop", "pepite-desktop")])
@pytest.mark.parametrize("start_status", [0, 1])
def test_cold_launch_waits_for_only_the_editor(desk, commands, fakes, command, client, start_status):
    fakes("systemd-run", LOG + f"exit {start_status}\n")
    with subprocess.Popen([*CLI, command], env=desk.env()) as launch:
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline and launch.poll() is None:
            if commands.exists() and "systemd-run" in commands.read_text():
                break
            time.sleep(0.02)
        check, start = commands.read_text().splitlines()
        assert check == "systemctl --user is-active --quiet pepite"
        assert start.startswith("systemd-run --user --unit=pepite --collect -q ")
        assert start.endswith(f"{sys.executable} -m pepite serve")
        for key in ("PATH", "PEPITE_DIR", "PEPITE_PORT", "PEPITE_INBOX"):
            assert f"-E {key} " in start
        desk.start()
        assert launch.wait(timeout=5) == 0
    desk.run([*CLI, command])
    assert [line.split()[0] for line in commands.read_text().splitlines()[2:]] == [client, client]


@pytest.mark.parametrize("command,client", [("open", "xdg-open"), ("desktop", "pepite-desktop")])
def test_missing_client_skips_startup(desk, commands, tmp_path, command, client):
    (tmp_path / "bin" / client).unlink()
    assert client in failure(desk, command)
    assert not commands.exists()


@pytest.mark.parametrize("command", ["open", "desktop"])
@pytest.mark.parametrize("status,body", [
    (500, STATE),
    (302, STATE),
    (200, {"error": "failed"}),
    (200, {**STATE, "error": "failed"}),
    (200, {**STATE, "sessions": {}}),
    (200, {**STATE, "clips": None}),
    (200, {**STATE, "projects": ""}),
    (200, {**STATE, "inbox": []}),
    (200, b"not JSON"),
])
def test_wrong_server_blocks_launch(desk, commands, command, status, body):
    paths = []

    class OtherServer(BaseHTTPRequestHandler):
        def do_GET(self):
            paths.append(self.path)
            self.send_response(status)
            if status == 302:
                self.send_header("Location", "/elsewhere")
            self.end_headers()
            self.wfile.write(body if isinstance(body, bytes) else json.dumps(body).encode())

    with HTTPServer(("127.0.0.1", 0), OtherServer) as server:
        desk.port = server.server_port
        thread = threading.Thread(target=server.serve_forever, args=(0.01,))
        thread.start()
        try:
            error = failure(desk, command)
        finally:
            server.shutdown()
            thread.join()
    assert paths == ["/api/state"]
    assert str(desk.port) in error and "PEPITE_PORT" in error
    assert not commands.exists()


def test_service_never_answers(desk, commands, fakes):
    fakes("systemd-run", LOG + "exit 1\n")
    error = failure(desk, "open")
    assert str(desk.port) in error and "pepite serve" in error
    assert "xdg-open" not in commands.read_text()


def test_missing_systemd_reports_manual_start(desk, commands, tmp_path):
    (tmp_path / "bin/systemctl").unlink()
    error = failure(desk, "desktop")
    assert str(desk.port) in error and "pepite serve" in error
    assert not commands.exists()


@pytest.mark.parametrize("command,client", [("open", "xdg-open"), ("desktop", "pepite-desktop")])
def test_broken_client_reports_launch_failure(desk, commands, fakes, command, client):
    fakes(client, "#!/missing-interpreter\n")
    desk.start()
    assert client in failure(desk, command)
    assert not commands.exists()


def test_autostart_keeps_both_services(desk, commands):
    desk.start()
    desk.run([*CLI, "autostart"])
    calls = commands.read_text().splitlines()
    assert "systemctl --user stop wow-recorder clipdesk" in calls
    assert [line.split()[-1] for line in calls if line.startswith("systemd-run ")] == ["watch", "serve"]
