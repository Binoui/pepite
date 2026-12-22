import os

from conftest import T0, make_session
from pepite.store import Store


def shift_piece(folder, index, seconds):
    path = folder / f"seg{index:05d}.m4s"
    written = path.stat().st_mtime + seconds
    os.utime(path, (written, written))


def test_wow_tag_after_a_wall_clock_step(tmp_path):
    folder = make_session(tmp_path, game="wow", tags=(T0 + 10, T0 + 31.6))
    for i in range(3, 6):
        shift_piece(folder, i, 0.6)

    session = Store(tmp_path).get(folder.name)
    assert session.tags() == [10, 31]
