"""Non-binding chapter suggestions and lineage hints (spec 5.2).  Nothing
here changes the index; the GUI shows the results for one-click accept."""
from __future__ import annotations

from typing import Dict, List, Optional

from .index import Index


def suggest_chapter(ix: Index, entry, playthrough: str, entries_by_folder: Dict[str, object]) -> Optional[dict]:
    """Return {'chapter': id, 'reason': text} or None.
    (b) same mission title as a snapshot already tagged with a chapter of this
    playthrough wins over (a) the chapter whose % range contains the save's %."""
    chs = ix.chapters_of(playthrough)
    if not chs:
        return None
    for folder, t in ix.tags.items():
        if t.get("playthrough") != playthrough or not t.get("chapter"):
            continue
        other = entries_by_folder.get(folder)
        if other is not None and other.mission and other.mission == entry.mission:
            c = ix.chapter(t["chapter"])
            if c:
                return {"chapter": c["id"], "reason": "same mission as %s" % folder}
    p = entry.percent
    if p is not None:
        for c in chs:
            lo, hi = c.get("pct_from"), c.get("pct_to")
            if lo is not None and hi is not None and lo <= p <= hi:
                return {"chapter": c["id"], "reason": "%.1f%% is in %g..%g" % (p, lo, hi)}
    return None


def lineage_hints(entries) -> Dict[str, int]:
    """Group snapshots per slot by time; a save whose % is lower than the
    previous one of the same slot starts a new lineage (probably another
    playthrough).  Returns {folder: lineage number} (1-based per slot)."""
    out: Dict[str, int] = {}
    by_slot: Dict[str, List] = {}
    for e in entries:
        if e.ok and e.saved:
            by_slot.setdefault(e.slot, []).append(e)
    for slot, lst in by_slot.items():
        lst.sort(key=lambda e: e.saved)
        n, last = 1, None
        for e in lst:
            if last is not None and e.percent is not None and e.percent + 0.01 < last:
                n += 1
            if e.percent is not None:
                last = e.percent
            out[e.folder] = n
    return out
