import os
from pathlib import Path

import pytest

from conftest import START, T0, make_session
from pepite.clock import Clock, Step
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


def test_steps_accumulate_and_interpolate_only_in_the_changed_piece(tmp_path):
    folder = make_session(tmp_path, (6, 7, 5, 4, 6, 7, 6, 5, 6), splits=(2, 7))
    for i, shift in enumerate((0, 0.02, -0.02, 0.5, 0.53, 0.49, -0.25, -0.24, -0.27)):
        shift_piece(folder, i, shift)

    session = Store(tmp_path).get(folder.name)
    clock = session.clock(session.part(1))
    assert clock.steps == (Step(18, 22, 0.5), Step(35, 41, -0.75))
    assert clock.session(8) == 21
    assert clock.of_session(21) == 8
    for part_t, wall_t in [(0, 13), (5, 18), (7, 20.25), (9, 22.5), (15, 28.5),
                           (22, 35.5), (25, 38.125), (28, 40.75), (30, 42.75)]:
        assert clock.wall(part_t) == pytest.approx(T0 + wall_t, abs=1e-6)
        assert clock.of_wall(T0 + wall_t) == pytest.approx(part_t, abs=1e-6)
    assert session.clock(session.part(2)).wall(0) == pytest.approx(T0 + 40.75, abs=1e-6)


@pytest.mark.parametrize("shifts", [
    (0, 0, 0),
    (0.03, -0.01, 0.04),
    (2.92, 0, 0),
    (0.2, 0.2, 0.2),
    (0.5, 0.62, 0.5),
    (-3, -3, -3),
])
def test_unconfirmed_or_excessive_shifts_stay_linear(tmp_path, shifts):
    folder = make_session(tmp_path)
    for i, shift in enumerate(shifts, 3):
        shift_piece(folder, i, shift)
    assert Store(tmp_path).get(folder.name).clock() == Clock(T0)


@pytest.mark.parametrize("game", ["cs2", "unknown"])
def test_other_games_keep_the_original_clock(tmp_path, game):
    folder = make_session(tmp_path, game=game)
    for i in range(3, 6):
        shift_piece(folder, i, 0.5)
    assert Store(tmp_path).get(folder.name).clock() == Clock(T0)


@pytest.mark.parametrize("missing", [True, False])
def test_unreliable_first_piece_falls_back_to_the_folder(tmp_path, missing):
    folder = make_session(tmp_path, (6,) * 7)
    for i in range(4, 7):
        shift_piece(folder, i, 0.5)
    if missing:
        (folder / "seg00000.m4s").unlink()
    else:
        shift_piece(folder, 0, 90)
    assert Store(tmp_path).get(folder.name).clock() == Clock(START)


@pytest.mark.parametrize("missing", [True, False])
def test_missing_or_unsafe_piece_breaks_the_sample_run(tmp_path, missing):
    folder = make_session(tmp_path, (6,) * 7)
    for i in range(4, 7):
        shift_piece(folder, i, 0.5)
    piece = folder / "seg00002.m4s"
    if missing:
        piece.unlink()
    else:
        piece.rename(tmp_path / piece.name)
        playlist = folder / "index.m3u8"
        playlist.write_text(playlist.read_text().replace(piece.name, "../" + piece.name))
    assert Store(tmp_path).get(folder.name).clock() == Clock(T0)


def test_live_append_confirms_a_second_step_without_rescanning_history(tmp_path, monkeypatch):
    folder = make_session(tmp_path, (6,) * 14, closed=False)
    (tmp_path / ".live").write_text(folder.name)
    for i in range(3, 12):
        shift_piece(folder, i, 0.5)
    store = Store(tmp_path)
    assert store.live().clock().steps == (Step(18, 24, 0.5),)

    original_stat = Path.stat
    reads = set()

    def track_piece(path, *args, **kwargs):
        if path.suffix == ".m4s":
            reads.add(path.name)
        return original_stat(path, *args, **kwargs)

    monkeypatch.setattr(Path, "stat", track_piece)
    assert store.get(folder.name).clock().steps == (Step(18, 24, 0.5),)
    assert len(reads) <= 1

    last = folder / "seg00014.m4s"
    last.touch()
    os.utime(last, (T0 + 90, T0 + 90))
    with (folder / "index.m3u8").open("a") as playlist:
        playlist.write("#EXTINF:6.000000,\nseg00014.m4s\n")
    assert store.live().clock().steps == (Step(18, 24, 0.5), Step(72, 78, -0.5))
    assert "seg00004.m4s" not in reads
