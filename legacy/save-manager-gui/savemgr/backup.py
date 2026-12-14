"""Zip backups of the whole saves root (P10, spec 5.5).

backups\\saves-<yyyyMMdd-HHmmss>.zip, top-level folder "saves", newest N kept.
Pruning old backups is the only deletion this program does.
"""
from __future__ import annotations

import os
import re
import shutil
import zipfile
from datetime import datetime, timedelta
from typing import List, Optional

from .live import rename_retry

RE_BACKUP = re.compile(r"^saves-\d{8}-\d{6}\.zip$", re.I)


class BackupError(RuntimeError):
    pass


def make_backup(saves_root: str, backups_dir: str, keep: int = 60,
                now: Optional[datetime] = None) -> str:
    """Zip saves_root (as 'saves/...') to a new backup, verify it, prune old ones."""
    if not os.path.isdir(saves_root):
        raise BackupError("No saves folder at %s" % saves_root)
    os.makedirs(backups_dir, exist_ok=True)
    now = (now or datetime.now()).replace(microsecond=0)
    while True:
        name = "saves-%s.zip" % now.strftime("%Y%m%d-%H%M%S")
        dest = os.path.join(backups_dir, name)
        if not os.path.exists(dest):
            break
        now += timedelta(seconds=1)
    tmp = dest + ".partial"
    expected = {}
    try:
        with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as z:
            z.write(saves_root, "saves/")
            for dp, dns, fns in os.walk(saves_root):
                dns.sort()
                rel = os.path.relpath(dp, saves_root)
                arc_dir = "saves" if rel == "." else "saves/" + rel.replace(os.sep, "/")
                if rel != ".":
                    z.write(dp, arc_dir + "/")
                for fn in sorted(fns):
                    p = os.path.join(dp, fn)
                    arc = arc_dir + "/" + fn
                    z.write(p, arc)
                    expected[arc] = os.path.getsize(p)
        verify_zip(tmp, expected)
        rename_retry(tmp, dest)
    except BaseException:
        if os.path.exists(tmp):
            try:
                os.remove(tmp)
            except OSError:
                pass
        raise
    prune(backups_dir, keep)
    return dest


def verify_zip(path: str, expected: dict):
    with zipfile.ZipFile(path) as z:
        bad = z.testzip()
        if bad:
            raise BackupError("Backup zip is corrupt at %s" % bad)
        sizes = {i.filename: i.file_size for i in z.infolist() if not i.filename.endswith("/")}
    if sizes != expected:
        raise BackupError("Backup zip does not contain exactly the saves folder's files")


def list_backups(backups_dir: str) -> List[str]:
    """Backup zips, newest first (by name, as saves.ps1)."""
    try:
        names = [n for n in os.listdir(backups_dir) if RE_BACKUP.match(n)]
    except OSError:
        return []
    return [os.path.join(backups_dir, n) for n in sorted(names, reverse=True)]


def prune(backups_dir: str, keep: int) -> List[str]:
    removed = []
    for p in list_backups(backups_dir)[max(1, keep):]:
        try:
            os.remove(p)
            removed.append(p)
        except OSError:
            pass
    return removed


def _norm_member(name: str) -> str:
    # Windows PowerShell 5.1's Compress-Archive writes '\' separators.
    return name.replace("\\", "/")


def extract_saves(zip_path: str, dest_dir: str) -> str:
    """Extract the zip's 'saves' folder into dest_dir/saves (dest_dir must be new).
    Handles '\\' separators and refuses unsafe member paths."""
    os.makedirs(dest_dir)
    root = os.path.join(dest_dir, "saves")
    with zipfile.ZipFile(zip_path) as z:
        for info in z.infolist():
            name = _norm_member(info.filename)
            parts = [p for p in name.split("/") if p not in ("",)]
            if not parts or parts[0].lower() != "saves":
                raise BackupError("Zip member outside 'saves': %s" % info.filename)
            if any(p in (".", "..") or ":" in p for p in parts):
                raise BackupError("Unsafe zip member: %s" % info.filename)
            target = os.path.join(root, *parts[1:])
            if name.endswith("/") or (info.file_size == 0 and info.filename.endswith("\\")):
                os.makedirs(target, exist_ok=True)
                continue
            os.makedirs(os.path.dirname(target), exist_ok=True)
            with z.open(info) as src, open(target, "wb") as dst:
                shutil.copyfileobj(src, dst)
    if not os.path.isdir(root):
        os.makedirs(root)
    return root
