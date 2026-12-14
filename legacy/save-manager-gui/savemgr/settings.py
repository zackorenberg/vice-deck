"""Paths and settings (settings.json in the GUI data folder)."""
from __future__ import annotations

import json
import os
from dataclasses import dataclass, field
from typing import Optional

from . import TITLE_ID

APP_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_GUI_DATA = os.path.join(APP_DIR, "data")
# Default shared root: the sibling save-manager folder (..\save-manager beside this one).
DEFAULT_SHARED_ROOT = os.path.join(os.path.dirname(APP_DIR), "save-manager")

DEFAULTS = {
    "shared_root": "",        # library\ and backups\ (shared with saves.ps1); "" = default
    "gui_data_root": "",      # index.json, sets\, trash\, savemgr.log; "" = default
    "larp_data_dir": "",      # override for the live data dir; "" = LARP_DATA_DIR / %LOCALAPPDATA%
    "keep_backups": 60,
    "geometry": "",
    "sash": [],
    "columns": {},
    "watcher": False,
}


def resolve_data_dir(override: str = "", environ=None) -> str:
    """P1: LARP_DATA_DIR (trimmed of spaces and quotes) else %LOCALAPPDATA%\\larp\\data."""
    env = os.environ if environ is None else environ
    if override:
        return override.strip().strip('"')
    v = env.get("LARP_DATA_DIR")
    if v:
        return v.strip().strip('"')
    local = env.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), "AppData", "Local")
    return os.path.join(local, "larp", "data")


def saves_root_for(data_dir: str) -> str:
    return os.path.join(data_dir, TITLE_ID, "saves")


@dataclass
class Settings:
    path: str
    values: dict = field(default_factory=dict)

    @classmethod
    def load(cls, path: Optional[str] = None) -> "Settings":
        path = path or os.path.join(DEFAULT_GUI_DATA, "settings.json")
        vals = dict(DEFAULTS)
        try:
            with open(path, "r", encoding="utf-8-sig") as f:
                data = json.load(f)
            if isinstance(data, dict):
                vals.update(data)
        except (OSError, ValueError):
            pass
        return cls(path=path, values=vals)

    def get(self, key, default=None):
        return self.values.get(key, DEFAULTS.get(key, default))

    def set(self, key, value):
        self.values[key] = value

    def save(self):
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.values, f, indent=2, sort_keys=True)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, self.path)

    # resolved paths
    @property
    def shared_root(self) -> str:
        return self.get("shared_root") or DEFAULT_SHARED_ROOT

    @property
    def gui_data_root(self) -> str:
        return self.get("gui_data_root") or DEFAULT_GUI_DATA

    @property
    def keep_backups(self) -> int:
        try:
            return max(1, int(self.get("keep_backups")))
        except (TypeError, ValueError):
            return 60
