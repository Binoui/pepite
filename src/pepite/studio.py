import json
import os
import re
import secrets
import tempfile
import threading
from datetime import datetime, timezone
from pathlib import Path

from .export import CLIP, MAX_FILENAME, Inbox, regular_file_in
from .handoff import FORMATS, history
from .store import NotFound

PROJECT_ID = re.compile(r"[0-9a-f]{32}")


class ConflictError(Exception):
    pass


def _fields(data: dict) -> dict:
    title, brief = data.get("title"), data.get("brief")
    if not isinstance(title, str) or not title.strip() or len(title) > 200:
        raise ValueError("Enter a project name of up to 200 characters.")
    if not isinstance(brief, str) or len(brief) > 10000:
        raise ValueError("Use up to 10,000 characters for the brief.")
    fmt = data.get("format")
    if not isinstance(fmt, str) or fmt not in FORMATS:
        raise ValueError("Choose an edit format.")
    clips = data.get("clips")
    if not isinstance(clips, list) or not 1 <= len(clips) <= 50:
        raise ValueError("Choose between 1 and 50 clips.")
    if any(not isinstance(c, str) or len(c) > MAX_FILENAME or not CLIP.fullmatch(c) for c in clips):
        raise ValueError("Invalid clip filename.")
    if len(set(clips)) != len(clips):
        raise ValueError("Choose each clip once.")
    return dict(title=title.strip(), clips=clips, brief=brief, format=fmt)


def _versions(folder: Path) -> list[str]:
    renders = folder / "renders"
    if renders.is_symlink():
        return []
    entries = []
    for path in renders.glob("*.mp4"):
        if regular_file_in(renders, path.name, CLIP):
            try:
                entries.append((path.stat().st_mtime_ns, path.name))
            except OSError:
                continue
    return [name for _, name in sorted(entries, reverse=True)]


def _write(path: Path, data: dict) -> None:
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False, encoding="utf-8") as f:
        tmp = Path(f.name)
        try:
            json.dump(data, f, indent=2, ensure_ascii=False)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
            tmp.replace(path)
        finally:
            tmp.unlink(missing_ok=True)


class Studio:
    def __init__(self, inbox: Inbox):
        self.inbox = inbox
        self.root = inbox.path / "studio"
        self._lock = threading.Lock()

    def _read(self, project_id: str) -> dict:
        if not isinstance(project_id, str) or not PROJECT_ID.fullmatch(project_id):
            raise ValueError("Invalid project ID.")
        folder = self.root / project_id
        path = folder / "project.json"
        if self.root.is_symlink() or folder.is_symlink() or path.is_symlink() or not path.is_file():
            raise NotFound("Project unavailable.")
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            if not isinstance(data, dict) or data.get("id") != project_id:
                raise ValueError
            rev, updated = data.get("rev"), data.get("updated")
            if type(rev) is not int or rev < 1 or not isinstance(updated, str) or not updated:
                raise ValueError
            return dict(id=project_id, rev=rev, updated=updated, **_fields(data))
        except (OSError, ValueError):
            raise NotFound("Cannot read this project.") from None

    def get(self, project_id: str) -> dict:
        data = self._read(project_id)
        folder = self.root / project_id
        return {**data, "versions": _versions(folder), "history": history(folder)}

    def projects(self) -> list[dict]:
        if self.root.is_symlink():
            return []
        projects = []
        for folder in self.root.glob("*"):
            if PROJECT_ID.fullmatch(folder.name):
                try:
                    projects.append(self.get(folder.name))
                except NotFound:
                    continue
        return sorted(projects, key=lambda p: p["updated"], reverse=True)

    def save(self, payload: dict) -> dict:
        fields = _fields(payload)
        with self._lock:
            if self.root.is_symlink():
                raise ValueError("Invalid Studio directory.")
            if "id" in payload:
                project_id, rev = payload["id"], payload.get("rev")
                if type(rev) is not int or rev < 1:
                    raise ValueError("Missing or invalid project revision.")
                current = self._read(project_id)
                if rev != current["rev"]:
                    raise ConflictError("Another tab saved this project. Copy your changes before reloading.")
                existing = current["clips"]
            else:
                if "rev" in payload:
                    raise ValueError("Missing project ID.")
                project_id, rev, existing = secrets.token_hex(16), 0, []
            for name in set(fields["clips"]).difference(existing):
                try:
                    self.inbox.clip(name)
                except NotFound:
                    raise ValueError(f"Unknown clip: {name}") from None
            folder = self.root / project_id
            if rev == 0:
                folder.mkdir(parents=True)
                (folder / "renders").mkdir()
            updated = datetime.now(timezone.utc).isoformat(timespec="microseconds").replace("+00:00", "Z")
            _write(folder / "project.json", dict(id=project_id, rev=rev + 1, updated=updated, **fields))
            return self.get(project_id)

    def render(self, project_id: str, file: str) -> Path:
        self._read(project_id)
        folder = self.root / project_id / "renders"
        if not folder.is_symlink() and (path := regular_file_in(folder, file, CLIP)):
            return path
        raise NotFound("No such render.")
