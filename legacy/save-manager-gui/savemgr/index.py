"""index.json: playthroughs, chapters, tags and set labels (spec 4.3).

Written atomically (temp file, flush, fsync, rename) with the previous copy
kept as index.json.bak.  A corrupt index.json falls back to the .bak.
IDs are stable ('pt1', 'ch1', ...) and never reused (counters are stored).
"""
from __future__ import annotations

import json
import os
import re
from datetime import datetime
from typing import Dict, List, Optional

SCHEMA = 1
RE_COLOR = re.compile(r"^#[0-9a-fA-F]{6}$")


class IndexError_(RuntimeError):
    pass


def _empty() -> dict:
    return {"schema": SCHEMA, "playthroughs": [], "chapters": [], "tags": {}, "sets": {},
            "trashed_tags": {}, "next_ids": {"pt": 1, "ch": 1}}


def _valid(d) -> bool:
    return (isinstance(d, dict) and isinstance(d.get("playthroughs", []), list)
            and isinstance(d.get("chapters", []), list) and isinstance(d.get("tags", {}), dict)
            and isinstance(d.get("sets", {}), dict))


class Index:
    def __init__(self, path: str):
        self.path = path
        self.bak = path + ".bak"
        self.data = _empty()
        self.recovered_from = ""     # "", "bak" or "empty" (when index.json was unreadable)

    # ------------------------------------------------------------------ load/save
    @classmethod
    def load(cls, path: str) -> "Index":
        ix = cls(path)
        for p, tag in ((path, ""), (path + ".bak", "bak")):
            if not os.path.exists(p):
                continue
            try:
                with open(p, "r", encoding="utf-8-sig") as f:
                    d = json.load(f)
                if not _valid(d):
                    raise ValueError("not an index")
            except (OSError, ValueError):
                ix.recovered_from = "empty"
                continue
            base = _empty()
            base.update(d)
            base.setdefault("next_ids", {})
            base["next_ids"].setdefault("pt", 1)
            base["next_ids"].setdefault("ch", 1)
            ix.data = base
            ix.recovered_from = tag if (tag or ix.recovered_from) else ""
            ix._fix_counters()
            return ix
        return ix

    def _fix_counters(self):
        for kind, key in (("pt", "playthroughs"), ("ch", "chapters")):
            mx = 0
            for o in self.data[key]:
                m = re.match(r"^%s(\d+)$" % kind, str(o.get("id", "")))
                if m:
                    mx = max(mx, int(m.group(1)))
            self.data["next_ids"][kind] = max(int(self.data["next_ids"].get(kind, 1)), mx + 1)

    def save(self):
        os.makedirs(os.path.dirname(os.path.abspath(self.path)), exist_ok=True)
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.data, f, indent=2, ensure_ascii=False)
            f.flush()
            os.fsync(f.fileno())
        # check what we wrote parses before rotating
        with open(tmp, "r", encoding="utf-8") as f:
            json.load(f)
        if os.path.exists(self.path):
            if self.recovered_from:
                # keep the unreadable file aside instead of overwriting the good .bak
                stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
                os.replace(self.path, "%s.corrupt-%s" % (self.path, stamp))
            else:
                os.replace(self.path, self.bak)
        os.replace(tmp, self.path)
        self.recovered_from = ""

    # ------------------------------------------------------------------ helpers
    def _new_id(self, kind: str) -> str:
        n = int(self.data["next_ids"][kind])
        self.data["next_ids"][kind] = n + 1
        return "%s%d" % (kind, n)

    @property
    def playthroughs(self) -> List[dict]:
        return self.data["playthroughs"]

    @property
    def chapters(self) -> List[dict]:
        return self.data["chapters"]

    @property
    def tags(self) -> Dict[str, dict]:
        return self.data["tags"]

    @property
    def sets(self) -> Dict[str, dict]:
        return self.data["sets"]

    def playthrough(self, pid: str) -> Optional[dict]:
        return next((p for p in self.playthroughs if p.get("id") == pid), None)

    def chapter(self, cid: str) -> Optional[dict]:
        return next((c for c in self.chapters if c.get("id") == cid), None)

    def chapters_of(self, pid: str) -> List[dict]:
        return sorted((c for c in self.chapters if c.get("playthrough") == pid),
                      key=lambda c: (c.get("order", 0), c.get("name", "")))

    @staticmethod
    def _clean_name(name: str) -> str:
        name = (name or "").strip()
        if not name:
            raise IndexError_("A name is required.")
        if len(name) > 120:
            raise IndexError_("Name is too long (120 characters at most).")
        return name

    # ------------------------------------------------------------------ playthroughs
    def add_playthrough(self, name: str, color: str = "", notes: str = "") -> dict:
        name = self._clean_name(name)
        if any(p["name"].lower() == name.lower() for p in self.playthroughs):
            raise IndexError_("A playthrough named '%s' already exists." % name)
        if color and not RE_COLOR.match(color):
            raise IndexError_("Colour must look like #4aa3ff")
        p = {"id": self._new_id("pt"), "name": name, "color": color, "notes": notes,
             "created": datetime.now().replace(microsecond=0).isoformat(),
             "order": len(self.playthroughs) + 1}
        self.playthroughs.append(p)
        return p

    def rename_playthrough(self, pid: str, name: str):
        p = self._need_pt(pid)
        name = self._clean_name(name)
        if any(q is not p and q["name"].lower() == name.lower() for q in self.playthroughs):
            raise IndexError_("A playthrough named '%s' already exists." % name)
        p["name"] = name

    def set_playthrough_color(self, pid: str, color: str):
        if color and not RE_COLOR.match(color):
            raise IndexError_("Colour must look like #4aa3ff")
        self._need_pt(pid)["color"] = color

    def set_playthrough_notes(self, pid: str, notes: str):
        self._need_pt(pid)["notes"] = notes

    def move_playthrough(self, pid: str, delta: int):
        lst = self.ordered_playthroughs()
        i = next(k for k, p in enumerate(lst) if p["id"] == pid)
        j = max(0, min(len(lst) - 1, i + delta))
        lst.insert(j, lst.pop(i))
        for k, p in enumerate(lst):
            p["order"] = k + 1

    def ordered_playthroughs(self) -> List[dict]:
        return sorted(self.playthroughs, key=lambda p: (p.get("order", 0), p.get("name", "")))

    def playthrough_usage(self, pid: str) -> int:
        n = sum(1 for t in self.tags.values() if t.get("playthrough") == pid)
        n += sum(1 for s in self.sets.values() if s.get("playthrough") == pid)
        return n

    def delete_playthrough(self, pid: str, move_to_inbox: bool = False):
        self._need_pt(pid)
        used = self.playthrough_usage(pid)
        chs = self.chapters_of(pid)
        if (used or chs) and not move_to_inbox:
            raise IndexError_("This playthrough still has %d save(s)/set(s) and %d chapter(s). "
                              "Move its saves first, or choose 'move saves to Inbox'." % (used, len(chs)))
        for folder, t in list(self.tags.items()):
            if t.get("playthrough") == pid:
                t["playthrough"] = ""
                t["chapter"] = ""
                self._drop_if_blank(folder)
        for s in self.sets.values():
            if s.get("playthrough") == pid:
                s["playthrough"] = ""
                s["chapter"] = ""
        self.data["chapters"] = [c for c in self.chapters if c.get("playthrough") != pid]
        self.data["playthroughs"] = [p for p in self.playthroughs if p["id"] != pid]

    def _need_pt(self, pid: str) -> dict:
        p = self.playthrough(pid)
        if not p:
            raise IndexError_("Unknown playthrough %s" % pid)
        return p

    # ------------------------------------------------------------------ chapters
    def add_chapter(self, pid: str, name: str, order: Optional[int] = None,
                    pct_from=None, pct_to=None, notes: str = "") -> dict:
        self._need_pt(pid)
        name = self._clean_name(name)
        if any(c["name"].lower() == name.lower() for c in self.chapters_of(pid)):
            raise IndexError_("This playthrough already has a chapter named '%s'." % name)
        if order is None:
            order = max([c.get("order", 0) for c in self.chapters_of(pid)] or [0]) + 1
        c = {"id": self._new_id("ch"), "playthrough": pid, "name": name, "order": int(order),
             "pct_from": _num(pct_from), "pct_to": _num(pct_to), "notes": notes}
        self.chapters.append(c)
        return c

    def rename_chapter(self, cid: str, name: str):
        c = self._need_ch(cid)
        name = self._clean_name(name)
        if any(o is not c and o["name"].lower() == name.lower() for o in self.chapters_of(c["playthrough"])):
            raise IndexError_("This playthrough already has a chapter named '%s'." % name)
        c["name"] = name

    def set_chapter_range(self, cid: str, pct_from, pct_to):
        c = self._need_ch(cid)
        c["pct_from"], c["pct_to"] = _num(pct_from), _num(pct_to)

    def move_chapter(self, cid: str, delta: int):
        c = self._need_ch(cid)
        lst = self.chapters_of(c["playthrough"])
        i = lst.index(c)
        j = max(0, min(len(lst) - 1, i + delta))
        lst.insert(j, lst.pop(i))
        for k, o in enumerate(lst):
            o["order"] = k + 1

    def chapter_usage(self, cid: str) -> int:
        return (sum(1 for t in self.tags.values() if t.get("chapter") == cid)
                + sum(1 for s in self.sets.values() if s.get("chapter") == cid))

    def delete_chapter(self, cid: str, move_to_inbox: bool = False):
        self._need_ch(cid)
        used = self.chapter_usage(cid)
        if used and not move_to_inbox:
            raise IndexError_("This chapter still has %d save(s)/set(s). Move them first, "
                              "or choose 'move saves to Inbox'." % used)
        for folder, t in list(self.tags.items()):
            if t.get("chapter") == cid:
                t["playthrough"] = ""
                t["chapter"] = ""
                self._drop_if_blank(folder)
        for s in self.sets.values():
            if s.get("chapter") == cid:
                s["chapter"] = ""
        self.data["chapters"] = [c for c in self.chapters if c["id"] != cid]

    def _need_ch(self, cid: str) -> dict:
        c = self.chapter(cid)
        if not c:
            raise IndexError_("Unknown chapter %s" % cid)
        return c

    # ------------------------------------------------------------------ tags
    def tag(self, folder: str) -> dict:
        t = self.tags.get(folder) or {}
        return {"playthrough": t.get("playthrough", ""), "chapter": t.get("chapter", ""),
                "note": t.get("note", ""), "pinned": bool(t.get("pinned", False))}

    def _check_pt_ch(self, playthrough: str, chapter: str):
        if chapter:
            c = self._need_ch(chapter)
            if playthrough and c["playthrough"] != playthrough:
                raise IndexError_("That chapter belongs to another playthrough.")
            playthrough = c["playthrough"]
        if playthrough:
            self._need_pt(playthrough)
        return playthrough or "", chapter or ""

    def assign(self, folders, playthrough: str = "", chapter: str = ""):
        """Set playthrough/chapter of several snapshots ('' and '' = Inbox)."""
        pt, ch = self._check_pt_ch(playthrough, chapter)
        for f in folders:
            t = self.tag(f)
            t["playthrough"], t["chapter"] = pt, ch
            self.tags[f] = t
            self._drop_if_blank(f)

    def set_note(self, folder: str, note: str):
        t = self.tag(folder)
        t["note"] = note or ""
        self.tags[folder] = t
        self._drop_if_blank(folder)

    def set_pinned(self, folders, pinned: bool):
        for f in folders:
            t = self.tag(f)
            t["pinned"] = bool(pinned)
            self.tags[f] = t
            self._drop_if_blank(f)

    def _drop_if_blank(self, folder: str):
        t = self.tags.get(folder)
        if t is not None and not (t.get("playthrough") or t.get("chapter") or t.get("note") or t.get("pinned")):
            del self.tags[folder]

    def forget_snapshot(self, folder: str):
        """On trash: drop from the index but remember the tag for an undo."""
        t = self.tags.pop(folder, None)
        if t:
            self.data.setdefault("trashed_tags", {})[folder] = t

    def remember_snapshot(self, folder: str):
        t = self.data.setdefault("trashed_tags", {}).pop(folder, None)
        if t:
            self.tags[folder] = t

    # ------------------------------------------------------------------ sets
    def set_label(self, name: str) -> dict:
        s = self.sets.get(name) or {}
        return {"playthrough": s.get("playthrough", ""), "chapter": s.get("chapter", ""),
                "note": s.get("note", ""), "path": s.get("path", "")}

    def register_set(self, name: str, path: str = "", playthrough: str = "", chapter: str = "",
                     note: str = ""):
        pt, ch = self._check_pt_ch(playthrough, chapter)
        self.sets[name] = {"playthrough": pt, "chapter": ch, "note": note, "path": path}

    def label_set(self, name: str, playthrough: str = "", chapter: str = "", note: Optional[str] = None):
        s = self.set_label(name)
        s["playthrough"], s["chapter"] = self._check_pt_ch(playthrough, chapter)
        if note is not None:
            s["note"] = note
        self.sets[name] = s

    def unregister_set(self, name: str):
        self.sets.pop(name, None)

    # ------------------------------------------------------------------ queries
    def missing(self, existing_folders) -> List[str]:
        ex = set(existing_folders)
        return sorted(f for f in self.tags if f not in ex)


def _num(v):
    if v is None or v == "":
        return None
    try:
        return float(v)
    except (TypeError, ValueError):
        raise IndexError_("Not a number: %r" % (v,))
