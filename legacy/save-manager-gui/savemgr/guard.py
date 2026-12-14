"""Game-running guard (spec 7.1, P11) and write-scope check (7.4).

Processes are listed with Windows' built-in ``tasklist`` (no psutil).  If the
list cannot be obtained on Windows the guard reports "unknown", which blocks
writes (safe side).
"""
from __future__ import annotations

import csv
import io
import os
import subprocess
from typing import Callable, List, Optional

GAME_PROCESSES = ("larp.exe", "game_scarlett_master.exe")


class GuardError(RuntimeError):
    """A write was refused by a safety rule."""


def _tasklist_names() -> Optional[List[str]]:
    if os.name != "nt":
        return None
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    try:
        r = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True,
                           text=True, errors="replace", timeout=20,
                           creationflags=flags, stdin=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError):
        return None
    if r.returncode != 0:
        return None
    names = []
    for row in csv.reader(io.StringIO(r.stdout)):
        if row:
            names.append(row[0].strip().lower())
    return names


def running_game_processes(lister: Optional[Callable[[], Optional[List[str]]]] = None):
    """Return (running_names, known).  ``known`` is False when the process list
    could not be read (non-Windows, or tasklist failed)."""
    names = (lister or _tasklist_names)()
    if names is None:
        return [], False
    low = {n.lower() for n in names}
    return [p for p in GAME_PROCESSES if p in low], True


class ProcessGuard:
    """Callable guard.  ``lister`` returns image names (e.g. 'larp.exe') or None.

    On a non-Windows host (tests) there is no tasklist; ``allow_unknown`` lets
    tests opt in explicitly.  On Windows an unreadable list blocks writes.
    """

    def __init__(self, lister=None, allow_unknown: Optional[bool] = None):
        self.lister = lister
        self.allow_unknown = (os.name != "nt") if allow_unknown is None else allow_unknown

    def status(self):
        return running_game_processes(self.lister)

    def check(self):
        running, known = self.status()
        if running:
            if "larp.exe" in running:
                raise GuardError("larp.exe is running. Close the game first: it keeps the save slots open.")
            raise GuardError("%s is running. Close the game first: it keeps the save slots open."
                             % ", ".join(running))
        if not known and not self.allow_unknown:
            raise GuardError("Could not check whether the game is running (tasklist failed), "
                             "so nothing was written.")


def _norm(p: str) -> str:
    return os.path.normcase(os.path.realpath(os.path.abspath(p)))


def is_inside(path: str, root: str) -> bool:
    p, r = _norm(path), _norm(root)
    try:
        return os.path.commonpath([p, r]) == r
    except ValueError:  # different drives on Windows
        return False


def ensure_inside(path: str, roots) -> None:
    """Refuse any write outside the allowed roots (spec 7.4)."""
    for r in roots:
        if r and is_inside(path, r):
            return
    raise GuardError("Refusing to write outside the allowed folders: %s" % path)
