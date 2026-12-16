import json


def test_show_in_folder_selects_the_local_mp4(desk, fakes, tmp_path):
    desk.inbox = tmp_path / "L'équipe #1"
    desk.inbox.mkdir()
    clip = desk.inbox / "arena-1.mp4"
    clip.touch()
    fakes("gdbus", """#!/bin/sh
printf '%s\n' "$@" > "$CALLS/reveal"
""")
    response = desk.request("/api/show-in-folder", {"file": clip.name}, {"Content-Type": "application/json"})
    assert response.status == 200 and response.json() == {}
    args = (fakes.calls / "reveal").read_text().splitlines()
    assert "org.freedesktop.FileManager1.ShowItems" in args
    assert json.loads(args[-2]) == [clip.as_uri()]


def test_show_in_folder_rejects_paths_and_cross_site_requests(desk, fakes, tmp_path):
    desk.inbox.mkdir()
    clip = desk.inbox / "arena-1.mp4"
    clip.touch()
    (desk.inbox / "link.mp4").symlink_to(clip)
    (tmp_path / "outside.mp4").touch()
    fakes("gdbus", '#!/bin/sh\ntouch "$CALLS/reveal"\n')
    endpoint = "/api/show-in-folder"
    headers = {"Content-Type": "application/json"}
    for file in ("../outside.mp4", str(clip), "link.mp4", "missing.mp4", "arena-1.json", None):
        assert desk.request(endpoint, {"file": file}, headers).status in (400, 404)
    for extra in ({"Origin": "null"}, {"Sec-Fetch-Site": "cross-site"}, {"Host": "example.com"}):
        assert desk.request(endpoint, {"file": clip.name}, {**headers, **extra}).status == 403
    assert desk.request(endpoint, {"file": clip.name, "path": str(clip)}, headers).status == 400
    assert not (fakes.calls / "reveal").exists()


def test_file_manager_error_gives_the_saved_location(desk, fakes):
    desk.inbox.mkdir()
    clip = desk.inbox / "arena-1.mp4"
    clip.touch()
    fakes("gdbus", "#!/bin/sh\nexit 1\n")
    response = desk.request("/api/show-in-folder", {"file": clip.name}, {"Content-Type": "application/json"})
    assert response.status == 500
    assert str(clip) in response.json()["error"]
