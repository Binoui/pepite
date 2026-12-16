import subprocess

import pytest

from conftest import needs_ffmpeg
from pepite.imports import Imports
from pepite.store import NotFound


def packets(path, stream):
    return subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", stream, "-show_data_hash", "sha256",
        "-show_entries", "packet=data_hash:packet_side_data=", "-of", "csv=p=0", str(path),
    ]).splitlines()


@needs_ffmpeg
def test_remux_preserves_video_and_audio_packets(tmp_path, media):
    original = tmp_path / "arena.MKV"
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(media / "old.mp4"), "-c", "copy", str(original)], check=True)
    imports = Imports(tmp_path / ".imports")
    recording = imports.add(original.name, [original.read_bytes()])
    assert recording.path.suffix == ".mp4"
    for stream in ("v", "a"):
        expected = packets(original, stream)
        assert expected and packets(recording.path, stream) == expected
    assert not list(imports.root.rglob("*.mkv"))


@needs_ffmpeg
@pytest.mark.parametrize("tracks", [
    ["-c:v", "mpeg4"], ["-c:a", "mp3"], ["-map", "0", "-map", "0:a"], ["-map", "0", "-map", "0:v"], ["-vn"],
])
def test_unsupported_tracks_leave_no_copy(tmp_path, media, tracks):
    original = tmp_path / "unsupported.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(media / "old.mp4"), "-t", "1", "-c", "copy",
                    *tracks, str(original)], check=True)
    imports = Imports(tmp_path / ".imports")
    with pytest.raises(ValueError, match="H.264"):
        imports.add(original.name, [original.read_bytes()])
    assert not list(imports.root.iterdir())


def test_interrupted_upload_is_never_visible(tmp_path):
    imports = Imports(tmp_path / ".imports")

    def chunks():
        yield b"partial file"
        assert not imports.sessions()
        raise OSError("disconnected")

    with pytest.raises(OSError):
        imports.add("raid.mp4", chunks())
    assert not list(imports.root.iterdir())


@needs_ffmpeg
def test_imports_refuse_symlinks(tmp_path, media):
    imports = Imports(tmp_path / ".imports")
    original = media / "old.mp4"
    recording = imports.add(original.name, [original.read_bytes()])
    folder = recording.path.parent
    for target in [recording.path, folder / "metadata.json", folder, imports.root]:
        saved = target.rename(tmp_path / "outside")
        target.symlink_to(saved)
        assert not imports.sessions()
        with pytest.raises(NotFound):
            imports.remove(recording.name)
        assert saved.exists()
        target.unlink()
        saved.rename(target)
    (folder / "00000.jpg").symlink_to(original)
    with pytest.raises(NotFound):
        imports.get(recording.name).thumb(0)
