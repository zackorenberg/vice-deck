"""Facade used by the CLI and the GUI.  Owns the paths, the index, the log
and THE guarded write routine: every write to the live saves goes through
``_guarded`` (game closed -> archive all slots -> zip backup -> staged,
verified write -> rename).  The GUI never touches the file system itself.
"""
from __future__ import annotations

import logging
import os
import re
import shutil
import threading
from dataclasses import dataclass, field
from datetime import datetime
from typing import Callable, Dict, List, Optional

from . import backup as bk
from . import format as fmt
from . import library as lib
from . import live
from .guard import GuardError, ProcessGuard, ensure_inside
from .index import Index
from .settings import Settings, resolve_data_dir, saves_root_for

log = logging.getLogger("savemgr")

EXPERIMENTAL_WARNING = ("EXPERIMENTAL cross-slot restore: if the game shows the slot as corrupt, "
                        "restore the newest zip in backups\\.")
RE_BAD_SET_CHARS = re.compile(r'[<>:"/\\|?*\x00-\x1f]')
RESERVED = {"con", "prn", "aux", "nul"} | {"com%d" % i for i in range(1, 10)} | {"lpt%d" % i for i in range(1, 10)}
NON_SLOT_CONTAINERS = ("Player", "SettingsProfileSettings")


class ManagerError(RuntimeError):
    pass


def validate_set_name(name: str) -> str:
    n = (name or "").strip()
    if not n or n in (".", "..") or RE_BAD_SET_CHARS.search(n) or n.endswith(".") \
            or n.split(".")[0].lower() in RESERVED or len(n) > 80 or n.startswith("."):
        raise ManagerError("Not a usable set name: %r (no \\ / : * ? \" < > |, not starting "
                           "or ending with a dot, 80 characters at most)" % name)
    return n


@dataclass
class PreviewRow:
    container: str            # SARC0003 / Player / ...
    action: str               # 'replace', 'add', 'remove', 'keep', 'unchanged'
    current: str              # human text of what is there now
    new: str                  # human text of what will be there
    current_hash: str = ""
    new_hash: str = ""


@dataclass
class Plan:
    kind: str                       # 'restore', 'restore-many', 'apply-set', 'restore-backup'
    title: str
    rows: List[PreviewRow]
    experimental: bool = False
    warnings: List[str] = field(default_factory=list)
    data: dict = field(default_factory=dict)


def _describe_slot(s: Optional[live.Slot]) -> str:
    if s is None:
        return "(empty)"
    i = s.info
    if i is None:
        return "? (unreadable header) %s" % s.hash[:10]
    return "%s %s  %s  [%s]" % (fmt.format_pct(i.percent).strip(), i.title, fmt.format_when(i.saved), s.hash[:10])


def _describe_entry(e: lib.Entry) -> str:
    return "%s %s  %s  [%s]" % (fmt.format_pct(e.percent).strip(), e.title,
                                fmt.format_when(e.saved), e.hash[:10])


class Manager:
    def __init__(self, settings: Optional[Settings] = None, guard: Optional[ProcessGuard] = None,
                 environ=None, now: Optional[Callable[[], datetime]] = None, setup_log: bool = True):
        self.settings = settings or Settings.load()
        self.guard = guard or ProcessGuard()
        self.environ = os.environ if environ is None else environ
        self._now = now or (lambda: datetime.now().replace(microsecond=0))
        self.write_lock = threading.Lock()
        self._index: Optional[Index] = None
        if setup_log:
            self._setup_log()

    # ------------------------------------------------------------------ paths
    @property
    def shared_root(self) -> str:
        return self.settings.shared_root

    @property
    def library_dir(self) -> str:
        return os.path.join(self.shared_root, "library")

    @property
    def backups_dir(self) -> str:
        return os.path.join(self.shared_root, "backups")

    @property
    def gui_data(self) -> str:
        return self.settings.gui_data_root

    @property
    def sets_dir(self) -> str:
        return os.path.join(self.gui_data, "sets")

    @property
    def trash_dir(self) -> str:
        return os.path.join(self.gui_data, "trash")

    @property
    def replaced_dir(self) -> str:
        return os.path.join(self.gui_data, "replaced")

    @property
    def log_path(self) -> str:
        return os.path.join(self.gui_data, "savemgr.log")

    @property
    def data_dir(self) -> str:
        return resolve_data_dir(self.settings.get("larp_data_dir") or "", self.environ)

    @property
    def saves_root(self) -> str:
        return saves_root_for(self.data_dir)

    def _setup_log(self):
        if any(getattr(h, "_savemgr", False) for h in log.handlers):
            return
        try:
            os.makedirs(self.gui_data, exist_ok=True)
            h = logging.FileHandler(self.log_path, encoding="utf-8")
            h.setFormatter(logging.Formatter("%(asctime)s %(levelname)s %(message)s"))
            h._savemgr = True
            log.addHandler(h)
            log.setLevel(logging.INFO)
        except OSError:
            pass

    # ------------------------------------------------------------------ index
    @property
    def index(self) -> Index:
        if self._index is None:
            self._index = Index.load(os.path.join(self.gui_data, "index.json"))
            if self._index.recovered_from:
                log.warning("index.json was unreadable; recovered from %s", self._index.recovered_from)
        return self._index

    def save_index(self):
        self.index.save()

    def reload_index(self):
        self._index = None
        return self.index

    # ------------------------------------------------------------------ read-only
    def slots(self) -> List[live.Slot]:
        return live.get_slots(self.saves_root)

    def slots_or_empty(self):
        try:
            return self.slots(), ""
        except live.LiveError as e:
            return [], str(e)

    def library(self) -> List[lib.Entry]:
        return lib.scan(self.library_dir)

    def provider(self) -> str:
        return live.get_provider(self.saves_root)

    def game_status(self):
        """(running process names, known)"""
        return self.guard.status()

    def list_lines(self) -> List[str]:
        """Exactly the lines `saves.ps1 list` prints (invariant culture)."""
        slots = self.slots()
        entries = [e for e in self.library() if e.ok]
        in_slot = {s.hash: s.name for s in slots}
        out = ["", "GAME SLOTS  (%s)" % self.saves_root]
        for s in slots:
            i = s.info
            when = fmt.format_when(i.saved) if i else ""
            out.append("  %s  %s  %-16s  %s" % (s.name, fmt.format_pct(i.percent if i else None), when,
                                                 i.title if i else ""))
        out.append("")
        out.append("LIBRARY  (%d saves, newest first)" % len(entries))
        for n, e in enumerate(entries, 1):
            mark = "  [in %s]" % in_slot[e.hash] if e.hash in in_slot else ""
            out.append("  %3d. %s  %s  %s  %s%s" % (n, e.slot, fmt.format_pct(e.percent),
                                                    fmt.format_when(e.saved), e.title, mark))
        out.append("")
        return out

    # ------------------------------------------------------------------ archive / backup
    def archive(self, say=None) -> lib.ArchiveResult:
        """P6: refuses while the game runs."""
        with self.write_lock:
            self.guard.check()
            return self._archive_unlocked(say)

    def _archive_unlocked(self, say=None) -> lib.ArchiveResult:
        res = lib.archive_slots(self.library_dir, self.slots(), now=self._now(), say=say)
        for e in res.added:
            log.info("archived %s", e.folder)
        return res

    def backup(self, say=None) -> str:
        with self.write_lock:
            self.guard.check()
            return self._backup_unlocked(say)

    def _backup_unlocked(self, say=None) -> str:
        z = bk.make_backup(self.saves_root, self.backups_dir, self.settings.keep_backups, now=self._now())
        log.info("backup %s", z)
        if say:
            say("Backup: %s" % z)
        return z

    def _guarded(self, op: str, write: Callable[[], object], say=None):
        """THE guarded routine for every write to the live saves (spec 5.4, 5.5, 7)."""
        with self.write_lock:
            self.guard.check()
            if say:
                say("Before writing: archiving every slot and zipping the saves folder ...")
            self._archive_unlocked(say)
            zip_path = self._backup_unlocked(say)
            self.guard.check()          # the game may have been started meanwhile
            log.info("%s: start (pre-write backup %s)", op, zip_path)
            try:
                result = write()
            except Exception as e:
                log.exception("%s failed (pre-write backup %s)", op, zip_path)
                raise ManagerError("%s failed: %s\nNothing was changed, or the change was undone. "
                                   "Pre-write backup: %s" % (op, e, zip_path)) from e
            log.info("%s: done", op)
            return result, zip_path

    # ------------------------------------------------------------------ restore snapshots
    def _target_for(self, entry: lib.Entry, to_slot: Optional[int]):
        if not fmt.RE_SLOT_NAME.match(entry.slot):
            raise ManagerError("Library entry has an unexpected slot name %r" % entry.slot)
        target = entry.slot
        if to_slot is not None:
            if not isinstance(to_slot, int) or not 0 <= to_slot <= 15:
                raise ManagerError("Target slot must be 0..15")
            target = fmt.slot_name(to_slot)
        return target, target != entry.slot

    def _container_for(self, target: str, slots: List[live.Slot], provider: Optional[str]):
        existing = next((s for s in slots if s.name == target), None)
        if existing:
            return existing.container_dir, existing
        if provider is None:
            provider = self.provider()
        return os.path.join(provider, fmt.container_dir_name(target)), None

    def plan_restore(self, entry: lib.Entry, to_slot: Optional[int] = None) -> Plan:
        return self.plan_restore_many([(entry, to_slot)])

    def plan_restore_many(self, items) -> Plan:
        """items: list of (entry, to_slot or None)."""
        slots = self.slots()
        provider = None
        rows, warn, writes = [], [], []
        experimental = False
        seen = set()
        for entry, to_slot in items:
            if not entry.ok:
                raise ManagerError("%s is damaged: %s" % (entry.folder, entry.damaged))
            target, cross = self._target_for(entry, to_slot)
            if target in seen:
                raise ManagerError("Two saves would go into %s" % target)
            seen.add(target)
            if provider is None:
                provider = self.provider()
            cdir, cur = self._container_for(target, slots, provider)
            n = fmt.highest_version_number(cdir) + 1
            experimental |= cross
            rows.append(PreviewRow(container=target, action="replace" if cur else "add",
                                   current=_describe_slot(cur),
                                   new=_describe_entry(entry) + ("  (from %s, EXPERIMENTAL)" % entry.slot if cross else "")
                                   + "  -> v%d" % n,
                                   current_hash=cur.hash if cur else "", new_hash=entry.hash))
            writes.append({"entry": entry.folder, "target": target, "cross": cross,
                           "to_slot": int(target[4:]), "container_dir": cdir,
                           "current_hash": cur.hash if cur else ""})
        if experimental:
            warn.append("EXPERIMENTAL: the save's header is rewritten for another slot (slot name at 0x128, "
                        "index at 0x15c, manifest). The CRC-like field and digest are not recalculated, so "
                        "the game may reject it. A backup zip is made first.")
        title = "Restore %d save(s)" % len(items) if len(items) > 1 else "Restore %s into %s" % (
            items[0][0].folder, writes[0]["target"])
        return Plan(kind="restore", title=title, rows=rows, experimental=experimental,
                    warnings=warn, data={"writes": writes})

    def _version_files(self, entry: lib.Entry, w: dict) -> Dict[str, bytes]:
        files = {}
        blobs = entry.blobs
        for i in range(len(blobs)):
            with open(os.path.join(entry.dir, str(i)), "rb") as f:
                files[str(i)] = f.read()
        if fmt.sha256_file(os.path.join(entry.dir, "0")) != entry.hash:
            raise ManagerError("%s: blob 0 does not match its info.json hash (damaged)" % entry.folder)
        if w["cross"]:
            files["0"] = fmt.patch_header_slot(files["0"], w["target"], w["to_slot"])
            files["manifest"] = fmt.build_manifest([w["target"], w["target"]] + list(blobs))
        else:
            with open(os.path.join(entry.dir, "manifest"), "rb") as f:
                files["manifest"] = f.read()
        return files

    def execute_restore(self, plan: Plan, allow_damaged: bool = False, say=None, fail_hook=None):
        if plan.kind != "restore":
            raise ManagerError("not a restore plan")
        entries = {e.folder: e for e in self.library()}
        todo = []
        for w in plan.data["writes"]:
            e = entries.get(w["entry"])
            if e is None or not e.ok:
                raise ManagerError("Library entry %s is gone or damaged" % w["entry"])
            if not lib.check_integrity(e) and not allow_damaged:
                raise ManagerError("%s is damaged (%s). Restore refused." % (e.folder, e.damaged))
            todo.append((e, w))

        def write():
            slots = {s.name: s for s in self.slots()}
            done = []
            for e, w in todo:
                cur = slots.get(w["target"])
                if (cur.hash if cur else "") != w["current_hash"]:
                    raise ManagerError("%s changed since the preview; nothing more was written. "
                                       "Written so far: %s" % (w["target"], ", ".join(done) or "none"))
                ensure_inside(w["container_dir"], [self.saves_root])
                files = self._version_files(e, w)
                n = live.write_version(live.VersionWrite(w["container_dir"], files), fail_hook=fail_hook)
                msg = "Restored into %s (version v%d): %s %s" % (w["target"], n, fmt.format_pct(e.percent), e.title)
                log.info(msg + " from " + e.folder)
                if say:
                    say(msg)
                    if w["cross"]:
                        say(EXPERIMENTAL_WARNING)
                done.append(w["target"])
            return done

        return self._guarded(plan.title, write, say)

    def restore(self, ident: str, to_slot: Optional[int] = None, say=None):
        """CLI parity with `saves.ps1 restore -Id n [-ToSlot k]` (no prompt)."""
        self.guard.check()
        e = lib.resolve(self.library(), ident)
        return self.execute_restore(self.plan_restore(e, to_slot), say=say)

    def free_slots(self) -> List[int]:
        used = {s.slot for s in self.slots()}
        return [k for k in range(15) if k not in used]

    # ------------------------------------------------------------------ sets
    def set_folders(self) -> Dict[str, str]:
        """name -> folder for registered sets and folders in data\\sets."""
        out = {}
        try:
            for e in sorted(os.scandir(self.sets_dir), key=lambda e: e.name.lower()):
                if e.is_dir() and not e.name.startswith("."):
                    out[e.name] = e.path
        except OSError:
            pass
        for name, s in self.index.sets.items():
            if s.get("path"):
                out[name] = s["path"]
            elif name not in out:
                out[name] = os.path.join(self.sets_dir, name)
        return out

    def set_path(self, name: str) -> str:
        p = self.set_folders().get(name)
        if not p:
            raise ManagerError("No set named %s" % name)
        return p

    @staticmethod
    def check_set_folder(path: str) -> Dict[str, str]:
        if not os.path.isdir(path):
            raise ManagerError("Set folder not found: %s" % path)
        cons = live.list_containers(path)
        if not cons:
            raise ManagerError("%s has no save containers (folders like SARC0000~f3a9b4e1a0576c96)." % path)
        bad = [c for c in cons if not fmt.container_name_is_valid(c)]
        if bad:
            raise ManagerError("Container names that do not match their hash: %s" % ", ".join(bad))
        return cons

    def save_live_as_set(self, name: str, playthrough: str = "", chapter: str = "", note: str = "") -> str:
        """Copy every container of the live provider folder into data\\sets\\<name>."""
        name = validate_set_name(name)
        with self.write_lock:
            self.guard.check()
            dest = os.path.join(self.sets_dir, name)
            if os.path.exists(dest) or name in self.index.sets:
                raise ManagerError("A set named %s already exists" % name)
            prov = self.provider()
            cons = live.list_containers(prov)
            os.makedirs(self.sets_dir, exist_ok=True)
            tmp = os.path.join(self.sets_dir, ".%s.partial" % name)
            live.remove_own_staging(tmp)
            try:
                os.mkdir(tmp)
                for cname, cpath in sorted(cons.items()):
                    shutil.copytree(cpath, os.path.join(tmp, cname))
                if live.tree_digest(tmp) != {k: v for k, v in live.tree_digest(prov).items()
                                             if k.split("/")[0] in cons}:
                    raise ManagerError("Copy verification failed (the live folder changed while copying?)")
                live.rename_retry(tmp, dest)
            except BaseException:
                live.remove_own_staging(tmp)
                raise
            self.index.register_set(name, "", playthrough, chapter, note)
            self.save_index()
            log.info("saved live saves as set %s", name)
            return dest

    def import_set(self, path: str, name: str = "", playthrough: str = "", chapter: str = "",
                   note: str = "", say=None) -> lib.ArchiveResult:
        """Register a provider-layout folder as a set (in place, read-only) and
        archive its SARC slots into the library (deduplicated)."""
        path = os.path.abspath(path)
        self.check_set_folder(path)
        name = validate_set_name(name or os.path.basename(path.rstrip("\\/")))
        if name in self.set_folders():
            raise ManagerError("A set named %s already exists" % name)
        with self.write_lock:
            res = lib.archive_slots(self.library_dir, live.slots_in_folder(path), now=self._now(), say=say)
            self.index.register_set(name, path, playthrough, chapter, note)
            self.save_index()
        log.info("imported set %s from %s (%d new snapshots)", name, path, len(res.added))
        return res

    def set_summary(self, name: str):
        """(containers dict, slots list) of a set."""
        p = self.set_path(name)
        return live.list_containers(p), live.slots_in_folder(p)

    def plan_apply_set(self, name: str, keep_player_settings: bool = False) -> Plan:
        path = self.set_path(name)
        set_cons = self.check_set_folder(path)
        prov = self.provider()
        live_cons = live.list_containers(prov)
        set_slots = {s.name: s for s in live.slots_in_folder(path)}
        live_slots = {s.name: s for s in live.slots_in_dirs(sorted(live_cons.values()))}
        rows, sources = [], {}
        warn = []
        names = sorted(set(set_cons) | set(live_cons), key=lambda n: (not n.upper().startswith("SARC"), n))
        for cname in names:
            base = cname.split("~")[0]
            in_set, in_live = cname in set_cons, cname in live_cons
            keep = in_live and (base in NON_SLOT_CONTAINERS) and (keep_player_settings or not in_set)
            if keep:
                sources[cname] = live_cons[cname]
                rows.append(PreviewRow(base, "keep", "current %s kept" % base, "(unchanged)"))
                if not in_set:
                    warn.append("The set has no %s container; your current one is kept." % base)
                continue
            if in_set:
                sources[cname] = set_cons[cname]
            cur = live_slots.get(base) if base.startswith("SARC") else None
            new = set_slots.get(base) if base.startswith("SARC") else None
            cur_txt = _describe_slot(cur) if base.startswith("SARC") else ("present" if in_live else "(none)")
            new_txt = _describe_slot(new) if base.startswith("SARC") else ("from set" if in_set else "(none)")
            if in_set and in_live:
                same = live.tree_digest(set_cons[cname]) == live.tree_digest(live_cons[cname])
                action = "unchanged" if same else "replace"
            elif in_set:
                action = "add"
            else:
                action, new_txt = "remove", "(empty: moved out with the old folder)"
            rows.append(PreviewRow(base, action, cur_txt, new_txt,
                                   cur.hash if cur else "", new.hash if new else ""))
        warn.append("Slots that are not in the set become empty. The whole current folder is zipped "
                    "first and also kept in data\\replaced.")
        return Plan(kind="apply-set", title="Apply set %s" % name, rows=rows, warnings=warn,
                    data={"set": name, "provider": prov, "sources": sources,
                          "live_digest": live.tree_digest(prov)})

    def _swap_folder(self, live_dir: str, build: Callable[[str], None], expected: dict, fail_hook=None):
        """Build a replacement for live_dir next to it, verify it, swap by two
        renames, verify again, and move the old folder out of the live tree.
        Any failure before the end puts the original folder back."""
        ensure_inside(live_dir, [os.path.dirname(self.saves_root)])
        staging = live_dir + ".savemgr-new"
        old = live_dir + ".savemgr-old"
        for p in (staging, old):
            if os.path.exists(p):
                raise ManagerError("A leftover %s is in the way; move it away and retry." % p)
        swapped = False
        try:
            os.mkdir(staging)
            build(staging)
            if live.tree_digest(staging) != expected:
                raise ManagerError("Verification of the new folder failed")
            if fail_hook:
                fail_hook("after-copy")
            live.rename_retry(live_dir, old)
            try:
                live.rename_retry(staging, live_dir)
            except BaseException:
                live.rename_retry(old, live_dir)
                raise
            swapped = True
            if fail_hook:
                fail_hook("after-swap")
            if live.tree_digest(live_dir) != expected:
                raise ManagerError("Verification after the swap failed")
        except BaseException:
            if swapped:
                failed = live_dir + ".savemgr-failed"
                try:
                    live.rename_retry(live_dir, failed)
                    live.rename_retry(old, live_dir)
                    live.remove_own_staging(failed)
                except Exception:
                    log.exception("rollback failed; restore the pre-write backup zip")
                    raise
            live.remove_own_staging(staging)
            raise
        # move the old folder out of the live tree (copy, verify, then remove the live copy)
        os.makedirs(self.replaced_dir, exist_ok=True)
        dest = os.path.join(self.replaced_dir, "%s_%s" % (self._now().strftime("%Y%m%d-%H%M%S"),
                                                          os.path.basename(live_dir)))
        k = 2
        while os.path.exists(dest):
            dest = "%s_%d" % (dest, k)
            k += 1
        try:
            shutil.copytree(old, dest)
            if live.tree_digest(dest) != live.tree_digest(old):
                raise ManagerError("copy of the old folder differs")
            shutil.rmtree(old)
        except Exception as e:
            log.warning("could not move %s out of the live folder: %s", old, e)
            return dest, "The old folder is still at %s (%s)" % (old, e)
        return dest, ""

    def execute_apply_set(self, plan: Plan, say=None, fail_hook=None):
        if plan.kind != "apply-set":
            raise ManagerError("not an apply-set plan")
        sources = plan.data["sources"]
        prov = plan.data["provider"]

        def write():
            if self.provider() != prov or live.tree_digest(prov) != plan.data["live_digest"]:
                raise ManagerError("The live saves changed since the preview; nothing was written.")
            expected = {}
            for cname, src in sources.items():
                for k, v in live.tree_digest(src).items():
                    expected[cname + "/" + k] = v
                expected[cname + "/"] = None

            def build(staging):
                for cname, src in sorted(sources.items()):
                    shutil.copytree(src, os.path.join(staging, cname))

            dest, warn = self._swap_folder(prov, build, expected, fail_hook)
            if say:
                say("Applied set %s. Old folder kept in %s" % (plan.data["set"], dest))
                if warn:
                    say(warn)
            return dest

        return self._guarded(plan.title, write, say)

    # ------------------------------------------------------------------ backups
    def backups(self) -> List[str]:
        return bk.list_backups(self.backups_dir)

    def plan_restore_backup(self, zip_path: str) -> Plan:
        name = os.path.basename(zip_path)
        if not bk.RE_BACKUP.match(name) or os.path.dirname(os.path.abspath(zip_path)) != os.path.abspath(self.backups_dir):
            raise ManagerError("Not a backup of this tool: %s" % zip_path)
        import zipfile
        with zipfile.ZipFile(zip_path) as z:
            members = [m.filename.replace("\\", "/") for m in z.infolist()]
        cons = sorted({p.split("/")[3] for p in members if p.count("/") >= 4 and p.split("/")[3]})
        rows = [PreviewRow(c.split("~")[0], "replace", "", "from %s" % name) for c in cons]
        return Plan(kind="restore-backup", title="Restore backup %s" % name, rows=rows,
                    warnings=["The whole saves folder is replaced by the zip's content. The current "
                              "folder is zipped first and also kept in data\\replaced."],
                    data={"zip": os.path.abspath(zip_path)})

    def execute_restore_backup(self, plan: Plan, say=None, fail_hook=None):
        zip_path = plan.data["zip"]
        root = self.saves_root

        def write():
            tmp = os.path.join(self.gui_data, ".extract.partial")
            live.remove_own_staging(tmp)
            try:
                src = bk.extract_saves(zip_path, tmp)
                expected = live.tree_digest(src)

                def build(staging):
                    os.rmdir(staging)
                    shutil.copytree(src, staging)

                dest, warn = self._swap_folder(root, build, expected, fail_hook)
            finally:
                live.remove_own_staging(tmp)
            if say:
                say("Restored %s. Old saves folder kept in %s" % (os.path.basename(zip_path), dest))
                if warn:
                    say(warn)
            return dest

        return self._guarded(plan.title, write, say)

    # ------------------------------------------------------------------ trash
    def trash(self, entries: List[lib.Entry]) -> List[str]:
        out = []
        with self.write_lock:
            for e in entries:
                out.append(lib.move_to_trash(e, self.trash_dir))
                self.index.forget_snapshot(e.folder)
                log.info("moved %s to trash", e.folder)
            self.save_index()
        return out

    def trashed(self) -> List[lib.Entry]:
        return lib.list_trash(self.trash_dir)

    def untrash(self, entries: List[lib.Entry]):
        with self.write_lock:
            for e in entries:
                lib.restore_from_trash(e, self.library_dir)
                self.index.remember_snapshot(e.folder)
                log.info("restored %s from trash", e.folder)
            self.save_index()


    # ------------------------------------------------------------------ chapter restore / export
    def chapter_restore_items(self, chapter_id: str, include_autosave: bool = False):
        """Newest snapshot per slot among the chapter's snapshots, each into its
        own slot (no header rewriting).  SARC0015 only when include_autosave."""
        tagged = {f for f, t in self.index.tags.items() if t.get("chapter") == chapter_id}
        best = {}
        for e in self.library():
            if e.ok and e.folder in tagged and (include_autosave or e.slot != "SARC0015"):
                if e.slot not in best or e.saved > best[e.slot].saved:
                    best[e.slot] = e
        return [(best[k], None) for k in sorted(best)]

    def export_zip(self, dest_zip: str, entries: Optional[List[lib.Entry]] = None,
                   set_name: Optional[str] = None) -> str:
        """Zip snapshot folders (or a set's containers) plus a README.txt."""
        import zipfile
        if os.path.exists(dest_zip):
            raise ManagerError("%s already exists" % dest_zip)
        tmp = dest_zip + ".partial"
        lines = ["Exported by the larp save manager on %s" % fmt.iso_s(self._now()), ""]
        try:
            with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as z:
                if set_name:
                    path = self.set_path(set_name)
                    cons = self.check_set_folder(path)
                    for s in live.slots_in_folder(path):
                        lines.append("%s  %s  %s" % (s.name, fmt.format_pct(s.info.percent if s.info else None),
                                                     s.info.title if s.info else "?"))
                    for cname, cpath in sorted(cons.items()):
                        for dp, dns, fns in os.walk(cpath):
                            for fn in sorted(fns):
                                full = os.path.join(dp, fn)
                                z.write(full, set_name + "/" + os.path.relpath(full, path).replace(os.sep, "/"))
                for e in entries or []:
                    lines.append("%s  %s  %s  %s" % (e.folder, e.slot, fmt.format_pct(e.percent), e.title))
                    for fn in sorted(os.listdir(e.dir)):
                        full = os.path.join(e.dir, fn)
                        if os.path.isfile(full):
                            z.write(full, e.folder + "/" + fn)
                z.writestr("README.txt", "\r\n".join(lines) + "\r\n")
            live.rename_retry(tmp, dest_zip)
        except BaseException:
            if os.path.exists(tmp):
                os.remove(tmp)
            raise
        return dest_zip

__all__ = ["Manager", "ManagerError", "GuardError", "Plan", "PreviewRow", "validate_set_name"]
