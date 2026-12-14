"""Snapshot library shared with saves.ps1 (P6-P8): scan, archive, dedupe,
integrity, trash.  Never rewrites an existing snapshot or info.json."""
from __future__ import annotations

import fnmatch
import json
import os
import shutil
from dataclasses import dataclass, field
from datetime import datetime
from typing import Callable, List, Optional

from . import format as fmt
from .live import Slot, rename_retry, remove_own_staging


class LibraryError(RuntimeError):
    pass


INFO_KEYS = ("slot", "title", "mission", "autosave", "percent", "saved", "archived", "hash", "blobs")


@dataclass
class Entry:
    folder: str                 # folder name (the snapshot's identity in index.json)
    dir: str
    info: Optional[dict]        # parsed info.json, None when damaged
    damaged: str = ""           # reason, "" when fine
    integrity: Optional[bool] = None   # None = not checked yet

    @property
    def ok(self) -> bool:
        return self.info is not None and not self.damaged

    def _get(self, k, default=None):
        return (self.info or {}).get(k, default)

    @property
    def slot(self) -> str:
        return self._get("slot") or ""

    @property
    def title(self) -> str:
        return self._get("title") or ""

    @property
    def mission(self) -> str:
        return self._get("mission") or ""

    @property
    def autosave(self) -> bool:
        return bool(self._get("autosave"))

    @property
    def percent(self) -> Optional[float]:
        p = self._get("percent")
        return float(p) if isinstance(p, (int, float)) and not isinstance(p, bool) else None

    @property
    def saved(self) -> Optional[datetime]:
        return fmt.parse_iso(self._get("saved"))

    @property
    def archived(self) -> Optional[datetime]:
        return fmt.parse_iso(self._get("archived"))

    @property
    def hash(self) -> str:
        return (self._get("hash") or "").lower()

    @property
    def blobs(self) -> List[str]:
        b = self._get("blobs")
        if isinstance(b, str):      # PowerShell unrolls a 1-element array
            return [b]
        return list(b) if isinstance(b, list) else []


def read_info(path: str):
    with open(path, "r", encoding="utf-8-sig") as f:
        d = json.load(f)
    if not isinstance(d, dict):
        raise ValueError("info.json is not an object")
    return d


def scan(library_dir: str) -> List[Entry]:
    """All snapshot folders.  Good entries first, newest save first (as
    saves.ps1 lists them; ties keep folder-name order); then damaged ones.
    Folders without info.json and our own temp folders are not entries, but
    folders with an unreadable info.json are returned as damaged."""
    good, bad = [], []
    try:
        dirs = sorted((e for e in os.scandir(library_dir) if e.is_dir()), key=lambda e: e.name.lower())
    except OSError:
        return []
    for d in dirs:
        if d.name.startswith("."):
            continue
        j = os.path.join(d.path, "info.json")
        if not os.path.isfile(j):
            continue                       # saves.ps1 skips these silently too
        try:
            info = read_info(j)
        except (OSError, ValueError) as e:
            bad.append(Entry(d.name, d.path, None, damaged="unreadable info.json: %s" % e))
            continue
        ent = Entry(d.name, d.path, info)
        if ent.saved is None:
            ent.damaged = "info.json has no valid 'saved' time"
            bad.append(ent)
            continue
        good.append(ent)
    good.sort(key=lambda e: e.saved, reverse=True)
    return good + bad


def check_integrity(e: Entry) -> bool:
    """blob 0 SHA-256 equals info.json hash and every blob + manifest exists."""
    if not e.info:
        e.integrity = False
        return False
    try:
        ok = (len(e.hash) == 64 and fmt.sha256_file(os.path.join(e.dir, "0")) == e.hash
              and all(os.path.isfile(os.path.join(e.dir, str(i))) for i in range(len(e.blobs)))
              and os.path.isfile(os.path.join(e.dir, "manifest")))
    except OSError:
        ok = False
    e.integrity = ok
    if not ok and not e.damaged:
        e.damaged = "files do not match info.json (hash or missing blob)"
    return ok


def resolve(entries: List[Entry], ident: str) -> Entry:
    """Resolve-Entry: list number (1..n over good entries) or a unique
    case-insensitive wildcard substring (-like "*id*") of the folder name."""
    good = [e for e in entries if e.ok]
    ident = (ident or "").strip()
    if ident.isdigit() and 1 <= int(ident) <= len(good):
        return good[int(ident) - 1]
    pat = "*%s*" % ident.lower()
    m = [e for e in good if fnmatch.fnmatchcase(e.folder.lower(), pat)]
    if len(m) == 1:
        return m[0]
    raise LibraryError("No single library save matches '%s' (use the number from the list)." % ident)


def make_info(slot: Slot, now: datetime) -> "dict":
    i = slot.info
    when = i.saved if (i and i.saved) else now
    return {
        "slot": slot.name,
        "title": i.title if i else None,
        "mission": i.mission if i else None,
        "autosave": i.autosave if i else None,
        "percent": fmt.Single(i.percent) if (i and i.percent is not None) else None,
        "saved": fmt.iso_s(when),
        "archived": fmt.iso_s(now),
        "hash": slot.hash,
        "blobs": list(slot.version.blobs),
    }


def folder_name_for(slot: Slot, now: datetime) -> str:
    when = slot.info.saved if (slot.info and slot.info.saved) else now
    return "%s_%s_%s" % (when.strftime("%Y%m%d-%H%M%S"), slot.name, slot.hash[:10])


def archive_slot(library_dir: str, slot: Slot, now: Optional[datetime] = None) -> Entry:
    """Copy one slot's current version into the library (P6) via a hidden temp
    folder that is renamed when complete.  Does not check for duplicates."""
    now = now or datetime.now().replace(microsecond=0)
    os.makedirs(library_dir, exist_ok=True)
    name = folder_name_for(slot, now)
    dest = os.path.join(library_dir, name)
    k = 2
    while os.path.exists(dest):            # never overwrite an existing folder
        dest = os.path.join(library_dir, "%s_%d" % (name, k))
        k += 1
    tmp = os.path.join(library_dir, ".%s.partial" % os.path.basename(dest))
    if os.path.exists(tmp):
        remove_own_staging(tmp)
    os.mkdir(tmp)
    try:
        n = len(slot.version.blobs)
        for i in range(n):
            shutil.copyfile(os.path.join(slot.version.dir, str(i)), os.path.join(tmp, str(i)))
        shutil.copyfile(os.path.join(slot.version.dir, "manifest"), os.path.join(tmp, "manifest"))
        if fmt.sha256_file(os.path.join(tmp, "0")) != slot.hash:
            raise LibraryError("Copy of %s changed while archiving (hash differs)" % slot.name)
        info = make_info(slot, now)
        with open(os.path.join(tmp, "info.json"), "wb") as f:
            f.write(fmt.info_json_bytes(info))
            f.flush()
            os.fsync(f.fileno())
        rename_retry(tmp, dest)
    except BaseException:
        remove_own_staging(tmp)
        raise
    return Entry(os.path.basename(dest), dest, read_info(os.path.join(dest, "info.json")))


@dataclass
class ArchiveResult:
    added: List[Entry] = field(default_factory=list)
    total: int = 0
    lines: List[str] = field(default_factory=list)


def archive_slots(library_dir: str, slots: List[Slot], now: Optional[datetime] = None,
                  say: Optional[Callable[[str], None]] = None) -> ArchiveResult:
    """Invoke-Archive minus the guard: dedupe by blob-0 SHA-256 against every
    library entry (including entries made by saves.ps1)."""
    res = ArchiveResult()
    os.makedirs(library_dir, exist_ok=True)
    known = {e.hash for e in scan(library_dir) if e.info}
    for s in slots:
        if s.hash in known:
            continue
        e = archive_slot(library_dir, s, now)
        known.add(s.hash)
        res.added.append(e)
        line = "  archived %s  %s  %s" % (s.name, fmt.format_pct(s.info.percent if s.info else None),
                                          s.info.title if s.info else "")
        res.lines.append(line)
        if say:
            say(line)
    res.total = len([e for e in scan(library_dir) if e.ok])
    line = "Library: %d new, %d in all (%s)" % (len(res.added), res.total, library_dir)
    res.lines.append(line)
    if say:
        say(line)
    return res


# --------------------------------------------------------------------------- trash
def move_to_trash(e: Entry, trash_dir: str) -> str:
    """Move a snapshot folder into trash (never deletes)."""
    os.makedirs(trash_dir, exist_ok=True)
    dest = os.path.join(trash_dir, e.folder)
    k = 2
    while os.path.exists(dest):
        dest = os.path.join(trash_dir, "%s_%d" % (e.folder, k))
        k += 1
    shutil.move(e.dir, dest)
    return dest


def list_trash(trash_dir: str) -> List[Entry]:
    return scan(trash_dir)


def restore_from_trash(trash_entry: Entry, library_dir: str) -> str:
    dest = os.path.join(library_dir, trash_entry.folder)
    if os.path.exists(dest):
        raise LibraryError("A library folder named %s already exists" % trash_entry.folder)
    shutil.move(trash_entry.dir, dest)
    return dest
