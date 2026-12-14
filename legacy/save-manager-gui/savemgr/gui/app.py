"""Main window.  The GUI never touches files itself: everything goes through
savemgr.manager.Manager (and its single guarded write routine)."""
from __future__ import annotations

import logging
import os
import sys
import threading
import traceback
import tkinter as tk
from datetime import datetime
from tkinter import filedialog, messagebox, ttk

from .. import __version__
from .. import format as fmt
from .. import library as lib
from .. import live
from .. import suggest
from ..index import IndexError_
from ..manager import Manager
from .dialogs import (ChoiceDialog, ErrorDialog, FieldsDialog, InfoDialog, PreviewDialog,
                      TagDialog)
from .worker import Worker

log = logging.getLogger("savemgr")

COLUMNS = (
    ("pin", "Pin", 40, "center"),
    ("slot", "Slot", 80, "w"),
    ("title", "Title (mission)", 240, "w"),
    ("pct", "%", 60, "e"),
    ("saved", "Saved in game", 130, "w"),
    ("archived", "Archived", 130, "w"),
    ("pt", "Playthrough", 120, "w"),
    ("ch", "Chapter", 120, "w"),
    ("note", "Note", 160, "w"),
    ("auto", "Auto", 50, "center"),
    ("hash", "Hash", 95, "w"),
    ("inslot", "In slot", 90, "w"),
)
COL_IDS = tuple(c[0] for c in COLUMNS)
SLOT_CHOICES = ["All slots"] + ["SARC%04d" % i for i in range(16)]
AUTO_CHOICES = ["Autosaves: all", "Autosaves only", "No autosaves"]


def _open_path(path):
    if hasattr(os, "startfile"):
        os.startfile(path)  # noqa: S606 (Windows Explorer)
    else:
        raise OSError("Opening folders is only supported on Windows")


class App:
    def __init__(self, root: tk.Tk, manager: Manager):
        self.root = root
        self.m = manager
        self.worker = Worker(root)
        self.entries = []
        self.by_folder = {}
        self.slots = []
        self.slot_err = ""
        self.in_slot = {}
        self.trash_entries = []
        self.sets = {}
        self.lineage = {}
        self.nav_map = {}
        self.row_map = {}
        self.nav_sel = ("all", None)
        self.sort_col, self.sort_rev = "saved", True
        self.game_running = False
        self._game_polling = False
        self._drag = None
        self.write_buttons = []
        self.status_var = tk.StringVar(value="Ready")
        self.game_var = tk.StringVar(value="Game: checking ...")
        self.live_var = tk.StringVar(value="")

        root.title("larp save manager %s" % __version__)
        root.report_callback_exception = self._tk_error
        try:
            style = ttk.Style(root)
            if "vista" in style.theme_names():
                style.theme_use("vista")
        except tk.TclError:
            pass
        geo = self.m.settings.get("geometry")
        root.geometry(geo if geo else "1400x780")
        root.minsize(900, 500)
        self._build_menu()
        self._build_toolbar()
        self._build_filters()
        self._build_panes()
        self._build_status()
        self._bind_keys()
        root.protocol("WM_DELETE_WINDOW", self.on_close)
        root.after(50, self._restore_layout)
        root.after(100, self.rescan)
        root.after(500, self.poll_game)
        if self.m.index.recovered_from:
            root.after(800, lambda: messagebox.showwarning(
                "Index recovered", "index.json could not be read; it was recovered from %s. The unreadable "
                "file is kept as index.json.corrupt-... in the data folder." % self.m.index.recovered_from,
                parent=root))

    # ================================================================== building
    def _build_menu(self):
        mb = tk.Menu(self.root)
        f = tk.Menu(mb, tearoff=0)
        f.add_command(label="Archive now", command=self.act_archive)
        f.add_command(label="Backup now (zip the saves folder)", command=self.act_backup)
        f.add_separator()
        f.add_command(label="Import set folder...", command=self.act_import_set)
        f.add_command(label="Save current live saves as set...", command=self.act_save_set)
        f.add_command(label="Export selection...", command=self.act_export)
        f.add_separator()
        f.add_command(label="Settings...", command=self.act_settings)
        f.add_separator()
        f.add_command(label="Quit", command=self.on_close)
        mb.add_cascade(label="File", menu=f)
        e = tk.Menu(mb, tearoff=0)
        e.add_command(label="Tag...", command=self.act_tag, accelerator="Ctrl+T")
        e.add_command(label="Pin / unpin", command=self.act_pin)
        e.add_command(label="Edit note", command=lambda: self.note_entry.focus_set())
        e.add_command(label="Rename playthrough / chapter / set label...", command=self.act_rename_node)
        e.add_separator()
        e.add_command(label="Move to trash", command=self.act_trash, accelerator="Del")
        e.add_command(label="Restore from trash", command=self.act_untrash)
        mb.add_cascade(label="Edit", menu=e)
        r = tk.Menu(mb, tearoff=0)
        r.add_command(label="Restore into its own slot...", command=self.act_restore)
        r.add_command(label="Restore into another slot (EXPERIMENTAL)...", command=self.act_restore_other)
        r.add_command(label="Restore chapter (each save into its own slot)...", command=self.act_restore_chapter)
        r.add_command(label="Apply set...", command=self.act_apply_set)
        r.add_separator()
        r.add_command(label="Restore from backup zip...", command=self.act_restore_backup)
        mb.add_cascade(label="Restore", menu=r)
        t = tk.Menu(mb, tearoff=0)
        t.add_command(label="Rescan", command=self.rescan, accelerator="F5")
        t.add_command(label="New playthrough...", command=self.act_new_playthrough)
        t.add_command(label="New chapter...", command=self.act_new_chapter)
        t.add_separator()
        t.add_command(label="Open live saves folder", command=lambda: self.open_folder(self._live_folder()))
        t.add_command(label="Open library folder", command=lambda: self.open_folder(self.m.library_dir))
        t.add_command(label="Open backups folder", command=lambda: self.open_folder(self.m.backups_dir))
        t.add_command(label="Open data folder", command=lambda: self.open_folder(self.m.gui_data))
        mb.add_cascade(label="Tools", menu=t)
        h = tk.Menu(mb, tearoff=0)
        h.add_command(label="Open log", command=lambda: self.open_folder(self.m.log_path))
        h.add_command(label="About", command=self.act_about)
        mb.add_cascade(label="Help", menu=h)
        self.root.configure(menu=mb)

    def _build_toolbar(self):
        bar = ttk.Frame(self.root, padding=(6, 4))
        bar.pack(side="top", fill="x")

        def btn(text, cmd, write=False):
            b = ttk.Button(bar, text=text, command=cmd)
            b.pack(side="left", padx=2)
            if write:
                self.write_buttons.append(b)
            return b

        btn("Archive now", self.act_archive, write=True)
        btn("Restore to its slot", self.act_restore, write=True)
        btn("Restore to other slot (exp.)", self.act_restore_other, write=True)
        btn("Apply set", self.act_apply_set, write=True)
        btn("Backup now", self.act_backup, write=True)
        ttk.Separator(bar, orient="vertical").pack(side="left", fill="y", padx=6)
        btn("Tag...", self.act_tag)
        btn("Pin", self.act_pin)
        btn("Move to trash", self.act_trash)
        ttk.Separator(bar, orient="vertical").pack(side="left", fill="y", padx=6)
        btn("Open library folder", lambda: self.open_folder(self.m.library_dir))
        btn("Rescan", self.rescan)

    def _build_filters(self):
        bar = ttk.Frame(self.root, padding=(6, 0, 6, 4))
        bar.pack(side="top", fill="x")
        ttk.Label(bar, text="Search").pack(side="left")
        self.search_var = tk.StringVar()
        self.search_entry = ttk.Entry(bar, textvariable=self.search_var, width=26)
        self.search_entry.pack(side="left", padx=(4, 10))
        self.slot_var = tk.StringVar(value=SLOT_CHOICES[0])
        ttk.Combobox(bar, textvariable=self.slot_var, values=SLOT_CHOICES, state="readonly",
                     width=11).pack(side="left", padx=(0, 10))
        self.auto_var = tk.StringVar(value=AUTO_CHOICES[0])
        ttk.Combobox(bar, textvariable=self.auto_var, values=AUTO_CHOICES, state="readonly",
                     width=15).pack(side="left", padx=(0, 10))
        ttk.Label(bar, text="% from").pack(side="left")
        self.pmin_var = tk.StringVar()
        ttk.Entry(bar, textvariable=self.pmin_var, width=6).pack(side="left", padx=(4, 4))
        ttk.Label(bar, text="to").pack(side="left")
        self.pmax_var = tk.StringVar()
        ttk.Entry(bar, textvariable=self.pmax_var, width=6).pack(side="left", padx=(4, 10))
        ttk.Label(bar, text="Saved from (YYYY-MM-DD)").pack(side="left")
        self.dmin_var = tk.StringVar()
        ttk.Entry(bar, textvariable=self.dmin_var, width=11).pack(side="left", padx=(4, 4))
        ttk.Label(bar, text="to").pack(side="left")
        self.dmax_var = tk.StringVar()
        ttk.Entry(bar, textvariable=self.dmax_var, width=11).pack(side="left", padx=(4, 10))
        ttk.Button(bar, text="Clear filters", command=self.clear_filters).pack(side="left")
        for v in (self.search_var, self.slot_var, self.auto_var, self.pmin_var, self.pmax_var,
                  self.dmin_var, self.dmax_var):
            v.trace_add("write", lambda *a: self.fill_table())

    def _build_panes(self):
        self.panes = ttk.Panedwindow(self.root, orient="horizontal")
        self.panes.pack(side="top", fill="both", expand=True, padx=6)

        # left: navigation tree
        left = ttk.Frame(self.panes)
        self.nav = ttk.Treeview(left, show="tree", selectmode="browse")
        nsb = ttk.Scrollbar(left, orient="vertical", command=self.nav.yview)
        self.nav.configure(yscrollcommand=nsb.set)
        self.nav.pack(side="left", fill="both", expand=True)
        nsb.pack(side="right", fill="y")
        self.nav.bind("<<TreeviewSelect>>", self._on_nav_select)
        self.nav.bind("<Button-3>", self._nav_menu)
        self.panes.add(left, weight=1)

        # centre: table
        mid = ttk.Frame(self.panes)
        self.table = ttk.Treeview(mid, columns=COL_IDS, show="headings", selectmode="extended")
        widths = self.m.settings.get("columns") or {}
        for cid, text, w, anchor in COLUMNS:
            self.table.heading(cid, text=text, command=lambda c=cid: self.sort_by(c))
            try:
                w = int(widths.get(cid, w))
            except (TypeError, ValueError):
                pass
            self.table.column(cid, width=w, anchor=anchor, stretch=(cid in ("title", "note")))
        tsb = ttk.Scrollbar(mid, orient="vertical", command=self.table.yview)
        hsb = ttk.Scrollbar(mid, orient="horizontal", command=self.table.xview)
        self.table.configure(yscrollcommand=tsb.set, xscrollcommand=hsb.set)
        hsb.pack(side="bottom", fill="x")
        self.table.pack(side="left", fill="both", expand=True)
        tsb.pack(side="right", fill="y")
        self.table.tag_configure("damaged", foreground="#b00000")
        self.table.tag_configure("notarchived", foreground="#b05a00")
        self.table.bind("<<TreeviewSelect>>", lambda e: self.show_detail())
        self.table.bind("<Button-3>", self._table_menu)
        self.table.bind("<ButtonPress-1>", self._drag_press)
        self.table.bind("<B1-Motion>", self._drag_motion)
        self.table.bind("<ButtonRelease-1>", self._drag_release)
        self.table.bind("<Double-Button-1>", self._on_double)
        self.table.bind("<Return>", lambda e: self.note_entry.focus_set())
        self.panes.add(mid, weight=4)

        # right: detail
        right = ttk.Frame(self.panes, padding=(6, 0, 0, 0))
        self.detail = tk.Text(right, width=46, wrap="word", state="disabled", relief="flat")
        self.detail.pack(side="top", fill="both", expand=True)
        nf = ttk.Frame(right)
        nf.pack(side="top", fill="x", pady=(6, 0))
        ttk.Label(nf, text="Note").pack(side="left")
        self.note_var = tk.StringVar()
        self.note_entry = ttk.Entry(nf, textvariable=self.note_var)
        self.note_entry.pack(side="left", fill="x", expand=True, padx=4)
        self.note_entry.bind("<Return>", lambda e: self.act_save_note())
        ttk.Button(nf, text="Save note", command=self.act_save_note).pack(side="left")
        bf = ttk.Frame(right)
        bf.pack(side="top", fill="x", pady=(6, 0))
        ttk.Button(bf, text="Copy path", command=self.act_copy_path).pack(side="left")
        ttk.Button(bf, text="Open folder", command=self.act_open_selected).pack(side="left", padx=4)
        self.panes.add(right, weight=2)

    def _build_status(self):
        bar = ttk.Frame(self.root, padding=(6, 2))
        bar.pack(side="bottom", fill="x")
        ttk.Label(bar, textvariable=self.game_var, width=34).pack(side="left")
        ttk.Separator(bar, orient="vertical").pack(side="left", fill="y", padx=6)
        ttk.Label(bar, textvariable=self.live_var).pack(side="left")
        self.progress = ttk.Progressbar(bar, mode="indeterminate", length=120)
        self.progress.pack(side="right")
        ttk.Label(bar, textvariable=self.status_var).pack(side="right", padx=8)

    def _bind_keys(self):
        r = self.root
        r.bind("<F5>", lambda e: self.rescan())
        r.bind("<Control-f>", lambda e: self.search_entry.focus_set())
        r.bind("<Control-t>", lambda e: self.act_tag())
        self.table.bind("<Delete>", lambda e: self.act_trash())

    def _restore_layout(self):
        pos = self.m.settings.get("sash") or []
        try:
            for i, p in enumerate(pos[:2]):
                self.panes.sashpos(i, int(p))
        except (tk.TclError, ValueError, TypeError):
            pass

    # ================================================================== errors / status
    def _tk_error(self, exc, val, tb):
        self.error(val, "".join(traceback.format_exception(exc, val, tb)))

    def error(self, e, detail=""):
        log.error("%s\n%s", e, detail)
        ErrorDialog(self.root, str(e), detail or str(e)).run()

    def status(self, text):
        self.status_var.set(text)

    def busy_refuse(self):
        if self.worker.busy:
            messagebox.showinfo("Busy", "Another operation is still running.", parent=self.root)
            return True
        return False

    def run_job(self, desc, fn, done_msg=None, show_output=False):
        lines = []

        def on_line(t):
            lines.append(t)
            self.status(t)

        def on_done(res):
            self.progress.stop()
            self.status(done_msg or ("%s: done" % desc))
            self.rescan()
            if show_output and lines:
                InfoDialog(self.root, desc, "\n".join(lines)).run()

        def on_error(err):
            self.progress.stop()
            self.status("%s: failed" % desc)
            e, tb = err
            self.rescan()
            self.error(e, ("\n".join(lines) + "\n\n" if lines else "") + tb)

        if self.worker.run(fn, on_done, on_error, on_line):
            self.status(desc + " ...")
            self.progress.start(12)
        else:
            self.busy_refuse()

    # ================================================================== data
    def rescan(self):
        try:
            self.entries = self.m.library()
        except Exception as e:
            self.entries = []
            self.error(e, traceback.format_exc())
        self.by_folder = {e.folder: e for e in self.entries}
        self.slots, self.slot_err = self.m.slots_or_empty()
        self.in_slot = {s.hash: s.name for s in self.slots}
        self.trash_entries = self.m.trashed()
        self.sets = self.m.set_folders()
        self.lineage = suggest.lineage_hints(self.entries)
        self.live_var.set("Live saves: %s" % (self.m.saves_root if not self.slot_err else self.slot_err))
        self.populate_nav()
        self.fill_table()
        self._start_integrity()

    def _start_integrity(self):
        ents = [e for e in self.entries if e.ok]

        def work():
            for e in ents:
                lib.check_integrity(e)
            self.worker.post(lambda v: self.fill_table(), None)

        threading.Thread(target=work, daemon=True).start()

    def _tag(self, folder):
        return self.m.index.tag(folder)

    def _pt_name(self, pid):
        p = self.m.index.playthrough(pid) if pid else None
        return p["name"] if p else ""

    def _ch_name(self, cid):
        c = self.m.index.chapter(cid) if cid else None
        return c["name"] if c else ""

    # ================================================================== navigation tree
    def populate_nav(self):
        ix = self.m.index
        good = [e for e in self.entries if e.ok or e.damaged]
        tags = {e.folder: self._tag(e.folder) for e in good}
        self.nav.delete(*self.nav.get_children())
        self.nav_map = {}

        def add(parent, kind, key, text, color=None):
            iid = "n%d" % len(self.nav_map)
            tagname = ()
            if color:
                tagname = ("c_" + color.lstrip("#"),)
                self.nav.tag_configure(tagname[0], foreground=color)
            self.nav.insert(parent, "end", iid=iid, text=text, open=True, tags=tagname)
            self.nav_map[iid] = (kind, key)
            return iid

        add("", "live", None, "Live game slots (%d)" % len(self.slots))
        add("", "all", None, "All saves (%d)" % len(good))
        add("", "inbox", None, "Inbox (%d)" % sum(1 for t in tags.values() if not t["playthrough"]))
        add("", "pinned", None, "Pinned (%d)" % sum(1 for t in tags.values() if t["pinned"]))
        for p in ix.ordered_playthroughs():
            n = sum(1 for t in tags.values() if t["playthrough"] == p["id"])
            pi = add("", "pt", p["id"], "%s (%d)" % (p["name"], n), p.get("color") or None)
            for c in ix.chapters_of(p["id"]):
                n = sum(1 for t in tags.values() if t["chapter"] == c["id"])
                rng = ""
                if c.get("pct_from") is not None and c.get("pct_to") is not None:
                    rng = "  [%g-%g%%]" % (c["pct_from"], c["pct_to"])
                add(pi, "ch", c["id"], "%s (%d)%s" % (c["name"], n, rng))
        si = add("", "sets", None, "Sets (%d)" % len(self.sets))
        for name in self.sets:
            lab = ix.set_label(name)
            extra = ""
            if lab["playthrough"]:
                extra = "  [%s%s]" % (self._pt_name(lab["playthrough"]),
                                      (" / " + self._ch_name(lab["chapter"])) if lab["chapter"] else "")
            add(si, "set", name, name + extra)
        add("", "trash", None, "Trash (%d)" % len(self.trash_entries))
        missing = ix.missing(self.by_folder.keys())
        if missing:
            add("", "missing", None, "Missing (%d)" % len(missing))
        # reselect
        for iid, v in self.nav_map.items():
            if v == self.nav_sel:
                self.nav.selection_set(iid)
                self.nav.see(iid)
                break
        else:
            first = next(iid for iid, v in self.nav_map.items() if v[0] == "all")
            self.nav_sel = ("all", None)
            self.nav.selection_set(first)

    def _on_nav_select(self, _e=None):
        sel = self.nav.selection()
        if sel and sel[0] in self.nav_map:
            if self.nav_map[sel[0]] != self.nav_sel:
                self.nav_sel = self.nav_map[sel[0]]
                self.fill_table()

    # ================================================================== table
    def clear_filters(self):
        self.search_var.set("")
        self.slot_var.set(SLOT_CHOICES[0])
        self.auto_var.set(AUTO_CHOICES[0])
        for v in (self.pmin_var, self.pmax_var, self.dmin_var, self.dmax_var):
            v.set("")

    @staticmethod
    def _float(s):
        try:
            return float(s.strip().replace(",", "."))
        except (ValueError, AttributeError):
            return None

    @staticmethod
    def _date(s):
        try:
            return datetime.strptime(s.strip(), "%Y-%m-%d")
        except (ValueError, AttributeError):
            return None

    def _passes(self, slot, title, note, pct, saved, auto, extra=""):
        q = self.search_var.get().strip().lower()
        if q and q not in ("%s %s %s" % (title, note, extra)).lower():
            return False
        sv = self.slot_var.get()
        if sv != SLOT_CHOICES[0] and slot != sv:
            return False
        av = self.auto_var.get()
        if av == AUTO_CHOICES[1] and not auto:
            return False
        if av == AUTO_CHOICES[2] and auto:
            return False
        lo, hi = self._float(self.pmin_var.get()), self._float(self.pmax_var.get())
        if (lo is not None or hi is not None) and pct is None:
            return False
        if lo is not None and pct < lo:
            return False
        if hi is not None and pct > hi:
            return False
        d0, d1 = self._date(self.dmin_var.get()), self._date(self.dmax_var.get())
        if (d0 or d1) and saved is None:
            return False
        if d0 and saved < d0:
            return False
        if d1 and saved.date() > d1.date():
            return False
        return True

    def _entry_rows(self, entries, trash=False):
        rows = []
        for e in entries:
            t = self._tag(e.folder) if not trash else {"playthrough": "", "chapter": "", "note": "", "pinned": False}
            if not self._passes(e.slot, e.title + " " + e.mission, t["note"], e.percent, e.saved, e.autosave, e.folder):
                continue
            bad = bool(e.damaged) or e.integrity is False
            title = ("[DAMAGED] " if bad else "") + (e.title or "(no info.json)")
            vals = {
                "pin": "*" if t["pinned"] else "",
                "slot": e.slot or "?",
                "title": title,
                "pct": fmt.format_pct(e.percent).strip(),
                "saved": fmt.format_when(e.saved),
                "archived": fmt.format_when(e.archived),
                "pt": self._pt_name(t["playthrough"]),
                "ch": self._ch_name(t["chapter"]),
                "note": t["note"],
                "auto": "auto" if e.autosave else "",
                "hash": e.hash[:10],
                "inslot": self.in_slot.get(e.hash, ""),
            }
            rows.append(("trash" if trash else "entry", e, vals, ("damaged",) if bad else ()))
        return rows

    def _slot_rows(self, slots, kind="slot"):
        lib_by_hash = {e.hash: e for e in self.entries if e.ok}
        rows = []
        for s in slots:
            i = s.info
            title = i.title if i else "? (unreadable header)"
            e = lib_by_hash.get(s.hash)
            t = self._tag(e.folder) if e else {"playthrough": "", "chapter": "", "note": "", "pinned": False}
            if not self._passes(s.name, title, t["note"], i.percent if i else None,
                                i.saved if i else None, i.autosave if i else False):
                continue
            vals = {
                "pin": "", "slot": s.name, "title": title,
                "pct": fmt.format_pct(i.percent if i else None).strip(),
                "saved": fmt.format_when(i.saved if i else None),
                "archived": fmt.format_when(e.archived) if e else "",
                "pt": self._pt_name(t["playthrough"]), "ch": self._ch_name(t["chapter"]),
                "note": t["note"], "auto": "auto" if (i and i.autosave) else "",
                "hash": s.hash[:10],
                "inslot": ("v%d" % s.version.number) + ("" if e else "  NOT ARCHIVED"),
            }
            rows.append((kind, s, vals, () if e else ("notarchived",)))
        return rows

    def current_rows(self):
        kind, key = self.nav_sel
        tags = lambda e: self._tag(e.folder)
        if kind == "live":
            return self._slot_rows(self.slots)
        if kind == "trash":
            return self._entry_rows(self.trash_entries, trash=True)
        if kind == "set":
            path = self.sets.get(key)
            return self._slot_rows(live.slots_in_folder(path) if path else [], kind="setslot")
        if kind == "sets":
            rows = []
            for name, path in self.sets.items():
                lab = self.m.index.set_label(name)
                vals = dict.fromkeys(COL_IDS, "")
                vals.update({"slot": "SET", "title": name, "pt": self._pt_name(lab["playthrough"]),
                             "ch": self._ch_name(lab["chapter"]), "note": lab["note"],
                             "inslot": "%d slots" % len(live.slots_in_folder(path))})
                rows.append(("setrow", name, vals, ()))
            return rows
        if kind == "missing":
            rows = []
            for f in self.m.index.missing(self.by_folder.keys()):
                t = self._tag(f)
                vals = dict.fromkeys(COL_IDS, "")
                vals.update({"title": f + "  (folder not found)", "pt": self._pt_name(t["playthrough"]),
                             "ch": self._ch_name(t["chapter"]), "note": t["note"]})
                rows.append(("missing", f, vals, ("damaged",)))
            return rows
        ents = self.entries
        if kind == "inbox":
            ents = [e for e in ents if not tags(e)["playthrough"]]
        elif kind == "pinned":
            ents = [e for e in ents if tags(e)["pinned"]]
        elif kind == "pt":
            ents = [e for e in ents if tags(e)["playthrough"] == key]
        elif kind == "ch":
            ents = [e for e in ents if tags(e)["chapter"] == key]
        return self._entry_rows(ents)

    def _sort_key(self, row):
        kind, obj, vals, _ = row
        c = self.sort_col
        if c == "pct":
            p = getattr(obj, "percent", None)
            if p is None and getattr(obj, "info", None) is not None and not isinstance(obj, lib.Entry):
                p = obj.info.percent
            return (p is None, p or 0.0)
        return (vals.get(c, "") == "", str(vals.get(c, "")).lower())

    def sort_by(self, col):
        if self.sort_col == col:
            self.sort_rev = not self.sort_rev
        else:
            self.sort_col, self.sort_rev = col, col in ("saved", "archived", "pct")
        self.fill_table()

    def fill_table(self):
        keep = {self._row_identity(iid) for iid in self.table.selection()}
        self.table.delete(*self.table.get_children())
        self.row_map = {}
        try:
            rows = self.current_rows()
        except Exception as e:
            rows = []
            self.status("Could not list: %s" % e)
        if self.sort_col:
            keyed = [(self._sort_key(r), r) for r in rows]
            full = [kr for kr in keyed if not kr[0][0]]
            empty = [kr[1] for kr in keyed if kr[0][0]]
            full.sort(key=lambda kr: kr[0][1], reverse=self.sort_rev)
            rows = [kr[1] for kr in full] + empty     # empty values always last
        reselect = []
        for n, row in enumerate(rows):
            iid = "r%d" % n
            kind, obj, vals, tg = row
            self.table.insert("", "end", iid=iid, values=[vals.get(c, "") for c in COL_IDS], tags=tg)
            self.row_map[iid] = (kind, obj)
            if self._row_identity(iid) in keep:
                reselect.append(iid)
        if reselect:
            self.table.selection_set(reselect)
        for cid, text, _w, _a in COLUMNS:
            arrow = (" v" if self.sort_rev else " ^") if cid == self.sort_col else ""
            self.table.heading(cid, text=text + arrow)
        self.show_detail()

    def _row_identity(self, iid):
        kind, obj = self.row_map.get(iid, (None, None))
        if isinstance(obj, lib.Entry):
            return (kind, obj.folder)
        if isinstance(obj, live.Slot):
            return (kind, obj.container_dir)
        return (kind, obj)

    def selected(self, kinds=("entry",)):
        out = []
        for iid in self.table.selection():
            kind, obj = self.row_map.get(iid, (None, None))
            if kind in kinds:
                out.append(obj)
        return out

    def _on_double(self, ev):
        iid = self.table.identify_row(ev.y)
        kind, obj = self.row_map.get(iid, (None, None))
        if kind == "setrow":
            self.nav_sel = ("set", obj)
            self.populate_nav()
            self.fill_table()

    # ================================================================== detail pane
    def show_detail(self):
        sel = self.table.selection()
        lines = []
        note = ""
        self._detail_path = ""
        if len(sel) > 1:
            lines.append("%d items selected" % len(sel))
        elif sel:
            kind, obj = self.row_map.get(sel[0], (None, None))
            if isinstance(obj, lib.Entry):
                e = obj
                self._detail_path = e.dir
                t = self._tag(e.folder)
                note = t["note"]
                lines += ["Folder: %s" % e.folder, "Path: %s" % e.dir, ""]
                if e.info:
                    lines += ["Slot: %s" % e.slot, "Title: %s" % e.title, "Mission: %s" % e.mission,
                              "Autosave: %s" % ("yes" if e.autosave else "no"),
                              "Completion: %s" % fmt.format_pct(e.percent).strip(),
                              "Saved in game: %s" % (e.info.get("saved") or "?"),
                              "Archived: %s" % (e.info.get("archived") or "?"),
                              "SHA-256 (blob 0): %s" % e.hash,
                              "Blobs: %s" % ", ".join(e.blobs)]
                h = fmt.read_save_info(os.path.join(e.dir, "0"))
                if h:
                    lines += ["Header slot name / index: %s / %d" % (h.slot_name, h.slot_index)]
                lines.append("")
                if e.damaged or e.integrity is False:
                    lines.append("DAMAGED: %s" % (e.damaged or "files do not match info.json"))
                elif e.integrity:
                    lines.append("Integrity: files match info.json")
                else:
                    lines.append("Integrity: not checked yet")
                lines.append("Currently in live slot: %s" % (self.in_slot.get(e.hash) or "no"))
                if kind == "entry":
                    lines.append("Playthrough: %s" % (self._pt_name(t["playthrough"]) or "(Inbox)"))
                    lines.append("Chapter: %s" % (self._ch_name(t["chapter"]) or "-"))
                    if e.folder in self.lineage:
                        lines.append("Lineage hint: %s line %d (a drop in %% starts a new line; "
                                     "a hint only)" % (e.slot, self.lineage[e.folder]))
                else:
                    lines.append("(in Trash)")
                lines += ["", "Files:"]
                try:
                    for fn in sorted(os.listdir(e.dir)):
                        p = os.path.join(e.dir, fn)
                        if os.path.isfile(p):
                            lines.append("  %-10s %10d bytes" % (fn, os.path.getsize(p)))
                except OSError:
                    pass
            elif isinstance(obj, live.Slot):
                s = obj
                self._detail_path = s.container_dir
                i = s.info
                lines += ["Container: %s" % os.path.basename(s.container_dir), "Path: %s" % s.container_dir,
                          "Version: v%d" % s.version.number, ""]
                if i:
                    lines += ["Title: %s" % i.title, "Completion: %s" % fmt.format_pct(i.percent).strip(),
                              "Saved in game: %s" % (fmt.iso_s(i.saved) if i.saved else "?"),
                              "Header slot name / index: %s / %d" % (i.slot_name, i.slot_index)]
                else:
                    lines.append("Header unreadable")
                lines.append("SHA-256 (blob 0): %s" % s.hash)
                e = next((x for x in self.entries if x.ok and x.hash == s.hash), None)
                lines.append("In library: %s" % (e.folder if e else "NO (use Archive now)"))
                if e:
                    note = self._tag(e.folder)["note"]
            elif kind == "setrow":
                p = self.sets.get(obj, "")
                self._detail_path = p
                lines += ["Set: %s" % obj, "Folder: %s" % p, ""]
                try:
                    for cname in sorted(live.list_containers(p)):
                        lines.append("  " + cname)
                except Exception:
                    pass
                note = self.m.index.set_label(obj)["note"]
            elif kind == "missing":
                lines += ["Tagged snapshot folder not found in the library:", obj, "",
                          "It was renamed or removed outside this program. Its tag is kept."]
        self.detail.configure(state="normal")
        self.detail.delete("1.0", "end")
        self.detail.insert("1.0", "\n".join(lines))
        self.detail.configure(state="disabled")
        self.note_var.set(note)

    # ================================================================== game status
    def poll_game(self):
        if not self._game_polling:
            self._game_polling = True

            def work():
                try:
                    st = self.m.game_status()
                except Exception:
                    st = ([], False)
                self.worker.post(self._on_game, st)

            threading.Thread(target=work, daemon=True).start()
        self.root.after(5000, self.poll_game)

    def _on_game(self, st):
        self._game_polling = False
        running, known = st
        self.game_running = bool(running)
        if running:
            self.game_var.set("GAME RUNNING (%s): writes disabled" % ", ".join(running))
        elif known:
            self.game_var.set("Game not running")
        else:
            self.game_var.set("Game check unavailable")
        state = "disabled" if running else "normal"
        for b in self.write_buttons:
            try:
                b.configure(state=state)
            except tk.TclError:
                pass

    def game_refuse(self):
        if self.game_running:
            messagebox.showwarning("Game running", "Close the game first: it keeps the save slots open.",
                                   parent=self.root)
            return True
        return False

    # ================================================================== actions: capture
    def act_archive(self):
        if self.busy_refuse() or self.game_refuse():
            return
        self.run_job("Archive", lambda say: self.m.archive(say=say), show_output=True)

    def act_backup(self):
        if self.busy_refuse() or self.game_refuse():
            return
        self.run_job("Backup", lambda say: self.m.backup(say=say), show_output=True)

    def act_save_set(self):
        if self.busy_refuse() or self.game_refuse():
            return
        r = FieldsDialog(self.root, "Save current live saves as set",
                         [("name", "Set name", ""), ("note", "Note", "")]).run()
        if not r or not r["name"]:
            return
        self.run_job("Save set", lambda say: self.m.save_live_as_set(r["name"], note=r["note"]),
                     done_msg="Saved set %s" % r["name"])

    def act_import_set(self):
        if self.busy_refuse():
            return
        path = filedialog.askdirectory(parent=self.root, initialdir=self.m.shared_root,
                                       title="Folder with containers (like UpTo20%)", mustexist=True)
        if not path:
            return
        path = os.path.normpath(path)
        r = FieldsDialog(self.root, "Import set", [("name", "Set name", os.path.basename(path)),
                                                    ("note", "Note", "")]).run()
        if not r or not r["name"]:
            return
        self.run_job("Import set", lambda say: self.m.import_set(path, r["name"], note=r["note"], say=say),
                     show_output=True)

    # ================================================================== actions: restore
    def _one_entry(self):
        ents = self.selected()
        if len(ents) != 1:
            messagebox.showinfo("Restore", "Select exactly one library save first.", parent=self.root)
            return None
        e = ents[0]
        if not e.ok:
            messagebox.showerror("Restore", "This save is damaged: %s" % e.damaged, parent=self.root)
            return None
        return e

    def _confirm_damaged(self, entries):
        bad = [e for e in entries if not lib.check_integrity(e)]
        if not bad:
            return True, False
        ok = messagebox.askyesno("Damaged save", "These saves do not match their info.json:\n%s\n\n"
                                 "Restore anyway?" % "\n".join(e.folder for e in bad),
                                 icon="warning", default="no", parent=self.root)
        return ok, ok

    def _run_restore_plan(self, plan, entries):
        ok, override = self._confirm_damaged(entries)
        if not ok:
            return
        if not PreviewDialog(self.root, plan).run():
            self.status("Restore cancelled")
            return
        self.run_job(plan.title, lambda say: self.m.execute_restore(plan, allow_damaged=override, say=say),
                     show_output=True)

    def act_restore(self):
        if self.busy_refuse() or self.game_refuse():
            return
        e = self._one_entry()
        if not e:
            return
        try:
            plan = self.m.plan_restore(e)
        except Exception as ex:
            return self.error(ex, traceback.format_exc())
        self._run_restore_plan(plan, [e])

    def act_restore_other(self):
        if self.busy_refuse() or self.game_refuse():
            return
        e = self._one_entry()
        if not e:
            return
        cur = {s.slot: s for s in self.slots}
        items, first_free = [], None
        for k in range(16):
            s = cur.get(k)
            if s is None and first_free is None and k < 15:
                first_free = k
            desc = "(free)" if s is None else "%s %s" % (fmt.format_pct(s.info.percent if s.info else None).strip(),
                                                          s.info.title if s.info else "?")
            items.append("SARC%04d   %s%s" % (k, desc, "   <- this save's own slot" if "SARC%04d" % k == e.slot else ""))
        r = ChoiceDialog(self.root, "Restore into another slot (EXPERIMENTAL)",
                         "EXPERIMENTAL: the save's header is rewritten for the chosen slot (as saves.ps1 -ToSlot). "
                         "The game may reject it; a backup zip is made first. The first free slot is preselected.",
                         items, preselect=first_free if first_free is not None else 0).run()
        if not r:
            return
        try:
            plan = self.m.plan_restore(e, r[0])
        except Exception as ex:
            return self.error(ex, traceback.format_exc())
        self._run_restore_plan(plan, [e])

    def act_restore_chapter(self):
        if self.busy_refuse() or self.game_refuse():
            return
        kind, key = self.nav_sel
        if kind != "ch":
            messagebox.showinfo("Restore chapter", "Select a chapter in the tree first.", parent=self.root)
            return
        auto = messagebox.askyesno("Restore chapter", "Also restore the chapter's newest autosave into "
                                   "SARC0015 (the autosave slot)?", default="no", parent=self.root)
        try:
            items = self.m.chapter_restore_items(key, include_autosave=auto)
            if not items:
                messagebox.showinfo("Restore chapter", "This chapter has no saves to restore.", parent=self.root)
                return
            plan = self.m.plan_restore_many(items)
        except Exception as ex:
            return self.error(ex, traceback.format_exc())
        self._run_restore_plan(plan, [e for e, _ in items])

    def act_apply_set(self):
        if self.busy_refuse() or self.game_refuse():
            return
        kind, key = self.nav_sel
        name = key if kind == "set" else None
        if kind == "sets":
            rows = self.selected(kinds=("setrow",))
            name = rows[0] if len(rows) == 1 else None
        if not name:
            messagebox.showinfo("Apply set", "Select a set under 'Sets' in the tree first.", parent=self.root)
            return
        r = ChoiceDialog(self.root, "Apply set %s" % name, "Which Player and Settings containers should the game use?",
                         ["Use the set's own Player and Settings (recommended: Player is part of the progress)",
                          "Keep my current Player and Settings"], preselect=0).run()
        if not r:
            return
        try:
            plan = self.m.plan_apply_set(name, keep_player_settings=(r[0] == 1))
        except Exception as ex:
            return self.error(ex, traceback.format_exc())
        if not PreviewDialog(self.root, plan, extra_check_text="I understand the live save folder is replaced "
                                                                 "by this set (slots not in the set become empty).").run():
            self.status("Apply set cancelled")
            return
        self.run_job(plan.title, lambda say: self.m.execute_apply_set(plan, say=say), show_output=True)

    def act_restore_backup(self):
        if self.busy_refuse() or self.game_refuse():
            return
        zips = self.m.backups()
        if not zips:
            messagebox.showinfo("Restore backup", "There are no backups yet.", parent=self.root)
            return
        r = ChoiceDialog(self.root, "Restore from backup", "Pick a backup zip (newest first). The whole live "
                         "saves folder is replaced by it; the current folder is zipped first.",
                         [os.path.basename(z) for z in zips]).run()
        if not r:
            return
        try:
            plan = self.m.plan_restore_backup(zips[r[0]])
        except Exception as ex:
            return self.error(ex, traceback.format_exc())
        if not PreviewDialog(self.root, plan, extra_check_text="I understand the whole live saves folder "
                                                                 "is replaced by this backup.").run():
            return
        self.run_job(plan.title, lambda say: self.m.execute_restore_backup(plan, say=say), show_output=True)

    # ================================================================== actions: tagging
    def _save_index(self):
        try:
            self.m.save_index()
        except Exception as e:
            self.error(e, traceback.format_exc())
        self.populate_nav()
        self.fill_table()

    def move_to(self, folders, pid, cid):
        if not folders:
            return
        try:
            self.m.index.assign(folders, pid, cid)
        except IndexError_ as e:
            return self.error(e)
        self._save_index()
        target = self._ch_name(cid) or self._pt_name(pid) or "Inbox"
        self.status("Moved %d save(s) to %s" % (len(folders), target))

    def act_tag(self):
        if self.busy_refuse():
            return
        kind, key = self.nav_sel
        if kind in ("set", "sets"):
            return self.act_label_set()
        ents = self.selected()
        if not ents:
            messagebox.showinfo("Tag", "Select one or more library saves first.", parent=self.root)
            return
        cur = self._tag(ents[0].folder) if len(ents) == 1 else None
        sug = None
        if len(ents) == 1 and not (cur or {}).get("chapter"):
            pids = [cur["playthrough"]] if cur and cur["playthrough"] else [p["id"] for p in self.m.index.ordered_playthroughs()]
            for pid in pids:
                sug = suggest.suggest_chapter(self.m.index, ents[0], pid, self.by_folder)
                if sug:
                    break
        r = TagDialog(self.root, self.m.index, len(ents), cur, sug).run()
        if r is None:
            return
        self.move_to([e.folder for e in ents], r[0], r[1])

    def act_label_set(self):
        kind, key = self.nav_sel
        name = key if kind == "set" else None
        if kind == "sets":
            rows = self.selected(kinds=("setrow",))
            name = rows[0] if len(rows) == 1 else None
        if not name:
            return
        cur = self.m.index.set_label(name)
        r = TagDialog(self.root, self.m.index, 1, cur).run()
        if r is None:
            return
        try:
            self.m.index.label_set(name, r[0], r[1])
        except IndexError_ as e:
            return self.error(e)
        self._save_index()

    def act_pin(self):
        ents = self.selected()
        if not ents:
            return
        pin = not all(self._tag(e.folder)["pinned"] for e in ents)
        self.m.index.set_pinned([e.folder for e in ents], pin)
        self._save_index()

    def act_save_note(self):
        sel = self.table.selection()
        if len(sel) != 1:
            return
        kind, obj = self.row_map.get(sel[0], (None, None))
        text = self.note_var.get().strip()
        if kind == "entry":
            self.m.index.set_note(obj.folder, text)
        elif kind == "slot":
            e = next((x for x in self.entries if x.ok and x.hash == obj.hash), None)
            if not e:
                messagebox.showinfo("Note", "Archive this slot first; notes belong to library saves.",
                                    parent=self.root)
                return
            self.m.index.set_note(e.folder, text)
        elif kind == "setrow":
            self.m.index.label_set(obj, self.m.index.set_label(obj)["playthrough"],
                                   self.m.index.set_label(obj)["chapter"], note=text)
        else:
            return
        self._save_index()
        self.status("Note saved")

    def act_trash(self):
        if self.busy_refuse():
            return
        ents = self.selected()
        if not ents:
            return
        if not messagebox.askyesno("Move to trash", "Move %d save(s) to the Trash?\n(They are moved to %s, "
                                   "not deleted.)" % (len(ents), self.m.trash_dir),
                                   default="no", parent=self.root):
            return
        try:
            self.m.trash(ents)
        except Exception as e:
            self.error(e, traceback.format_exc())
        self.rescan()

    def act_untrash(self):
        if self.busy_refuse():
            return
        ents = self.selected(kinds=("trash",))
        if not ents:
            messagebox.showinfo("Trash", "Open the Trash node and select saves first.", parent=self.root)
            return
        try:
            self.m.untrash(ents)
        except Exception as e:
            self.error(e, traceback.format_exc())
        self.rescan()

    def act_export(self):
        if self.busy_refuse():
            return
        kind, key = self.nav_sel
        ents = self.selected(kinds=("entry", "trash"))
        set_name = None
        if not ents and kind == "set":
            set_name = key
        elif not ents and kind in ("ch", "pt"):
            field = "chapter" if kind == "ch" else "playthrough"
            ents = [e for e in self.entries if e.ok and self._tag(e.folder)[field] == key]
        if not ents and not set_name:
            messagebox.showinfo("Export", "Select saves, a set, a chapter or a playthrough first.", parent=self.root)
            return
        dest = filedialog.asksaveasfilename(parent=self.root, defaultextension=".zip",
                                            filetypes=[("Zip files", "*.zip")], title="Export to zip")
        if not dest:
            return
        self.run_job("Export", lambda say: self.m.export_zip(os.path.normpath(dest), ents, set_name),
                     done_msg="Exported to %s" % dest)

    # ================================================================== actions: playthroughs
    def _selected_node(self):
        return self.nav_sel

    def act_new_playthrough(self):
        r = FieldsDialog(self.root, "New playthrough", [("name", "Name", ""), ("color", "Colour (#rrggbb)", ""),
                                                        ("notes", "Notes", "")]).run()
        if not r:
            return
        try:
            p = self.m.index.add_playthrough(r["name"], r["color"], r["notes"])
        except IndexError_ as e:
            return self.error(e)
        self.nav_sel = ("pt", p["id"])
        self._save_index()

    def act_new_chapter(self, pid=None):
        kind, key = self.nav_sel
        if pid is None:
            if kind == "pt":
                pid = key
            elif kind == "ch":
                pid = self.m.index.chapter(key)["playthrough"]
        if not pid:
            messagebox.showinfo("New chapter", "Select a playthrough in the tree first.", parent=self.root)
            return
        r = FieldsDialog(self.root, "New chapter in %s" % self._pt_name(pid),
                         [("name", "Name", ""), ("from", "Completion % from (optional)", ""),
                          ("to", "Completion % to (optional)", ""), ("notes", "Notes", "")]).run()
        if not r:
            return
        try:
            c = self.m.index.add_chapter(pid, r["name"], pct_from=r["from"] or None, pct_to=r["to"] or None,
                                         notes=r["notes"])
        except IndexError_ as e:
            return self.error(e)
        self.nav_sel = ("ch", c["id"])
        self._save_index()

    def act_rename_node(self):
        kind, key = self.nav_sel
        try:
            if kind == "pt":
                p = self.m.index.playthrough(key)
                r = FieldsDialog(self.root, "Edit playthrough", [("name", "Name", p["name"]),
                                                                 ("color", "Colour (#rrggbb)", p.get("color", "")),
                                                                 ("notes", "Notes", p.get("notes", ""))]).run()
                if not r:
                    return
                self.m.index.rename_playthrough(key, r["name"])
                self.m.index.set_playthrough_color(key, r["color"])
                self.m.index.set_playthrough_notes(key, r["notes"])
            elif kind == "ch":
                c = self.m.index.chapter(key)
                r = FieldsDialog(self.root, "Edit chapter", [
                    ("name", "Name", c["name"]),
                    ("from", "Completion % from", "" if c.get("pct_from") is None else c["pct_from"]),
                    ("to", "Completion % to", "" if c.get("pct_to") is None else c["pct_to"])]).run()
                if not r:
                    return
                self.m.index.rename_chapter(key, r["name"])
                self.m.index.set_chapter_range(key, r["from"] or None, r["to"] or None)
            elif kind in ("set", "sets"):
                return self.act_label_set()
            else:
                messagebox.showinfo("Rename", "Select a playthrough, chapter or set in the tree.", parent=self.root)
                return
        except IndexError_ as e:
            return self.error(e)
        self._save_index()

    def act_move_node(self, delta):
        kind, key = self.nav_sel
        if kind == "pt":
            self.m.index.move_playthrough(key, delta)
        elif kind == "ch":
            self.m.index.move_chapter(key, delta)
        else:
            return
        self._save_index()

    def act_delete_node(self):
        kind, key = self.nav_sel
        ix = self.m.index
        if kind not in ("pt", "ch"):
            return
        name = self._pt_name(key) if kind == "pt" else self._ch_name(key)
        try:
            (ix.delete_playthrough if kind == "pt" else ix.delete_chapter)(key)
        except IndexError_ as e:
            if not messagebox.askyesno("Not empty", "%s\n\nMove its saves to the Inbox and delete '%s'?" % (e, name),
                                       default="no", icon="warning", parent=self.root):
                return
            (ix.delete_playthrough if kind == "pt" else ix.delete_chapter)(key, move_to_inbox=True)
        self.nav_sel = ("all", None)
        self._save_index()

    # ================================================================== context menus
    def _move_menu(self, parent, folders):
        mm = tk.Menu(parent, tearoff=0)
        mm.add_command(label="Inbox (no playthrough)", command=lambda: self.move_to(folders, "", ""))
        for p in self.m.index.ordered_playthroughs():
            mm.add_separator()
            mm.add_command(label=p["name"], command=lambda pid=p["id"]: self.move_to(folders, pid, ""))
            for c in self.m.index.chapters_of(p["id"]):
                mm.add_command(label="      " + c["name"],
                               command=lambda pid=p["id"], cid=c["id"]: self.move_to(folders, pid, cid))
        return mm

    def _popup(self, menu, ev):
        try:
            menu.tk_popup(ev.x_root, ev.y_root)
        finally:
            menu.grab_release()

    def _table_menu(self, ev):
        iid = self.table.identify_row(ev.y)
        if iid and iid not in self.table.selection():
            self.table.selection_set(iid)
        m = tk.Menu(self.root, tearoff=0)
        ents = self.selected()
        trash = self.selected(kinds=("trash",))
        setrows = self.selected(kinds=("setrow",))
        st = "disabled" if self.game_running else "normal"
        if ents:
            folders = [e.folder for e in ents]
            m.add_command(label="Restore into its own slot...", command=self.act_restore, state=st)
            m.add_command(label="Restore into another slot (EXPERIMENTAL)...", command=self.act_restore_other,
                          state=st)
            m.add_separator()
            m.add_cascade(label="Move to", menu=self._move_menu(m, folders))
            m.add_command(label="Tag...", command=self.act_tag)
            m.add_command(label="Pin / unpin", command=self.act_pin)
            m.add_command(label="Edit note", command=lambda: self.note_entry.focus_set())
            m.add_separator()
            m.add_command(label="Copy path", command=self.act_copy_path)
            m.add_command(label="Open folder", command=self.act_open_selected)
            m.add_command(label="Export...", command=self.act_export)
            m.add_separator()
            m.add_command(label="Move to trash", command=self.act_trash)
        elif trash:
            m.add_command(label="Restore from trash", command=self.act_untrash)
            m.add_command(label="Open folder", command=self.act_open_selected)
        elif setrows:
            m.add_command(label="Apply set...", command=self.act_apply_set, state=st)
            m.add_command(label="Label set (playthrough / chapter)...", command=self.act_label_set)
            m.add_command(label="Open folder", command=self.act_open_selected)
        else:
            m.add_command(label="Archive now", command=self.act_archive, state=st)
            m.add_command(label="Rescan", command=self.rescan)
        self._popup(m, ev)

    def _nav_menu(self, ev):
        iid = self.nav.identify_row(ev.y)
        if iid:
            self.nav.selection_set(iid)
            self._on_nav_select()
        kind, key = self.nav_sel
        st = "disabled" if self.game_running else "normal"
        m = tk.Menu(self.root, tearoff=0)
        m.add_command(label="New playthrough...", command=self.act_new_playthrough)
        if kind in ("pt", "ch"):
            m.add_command(label="New chapter...", command=self.act_new_chapter)
            m.add_separator()
            m.add_command(label="Edit (name, colour, % range)...", command=self.act_rename_node)
            m.add_command(label="Move up", command=lambda: self.act_move_node(-1))
            m.add_command(label="Move down", command=lambda: self.act_move_node(1))
            m.add_command(label="Delete...", command=self.act_delete_node)
            m.add_separator()
            m.add_command(label="Export as zip...", command=self.act_export)
            if kind == "ch":
                m.add_command(label="Restore chapter...", command=self.act_restore_chapter, state=st)
        elif kind in ("sets", "set"):
            m.add_separator()
            m.add_command(label="Save current live saves as set...", command=self.act_save_set, state=st)
            m.add_command(label="Import set folder...", command=self.act_import_set)
            if kind == "set":
                m.add_separator()
                m.add_command(label="Apply set...", command=self.act_apply_set, state=st)
                m.add_command(label="Label set (playthrough / chapter)...", command=self.act_label_set)
                m.add_command(label="Export as zip...", command=self.act_export)
                m.add_command(label="Open folder", command=lambda: self.open_folder(self.sets.get(key, "")))
        elif kind == "live":
            m.add_separator()
            m.add_command(label="Archive now", command=self.act_archive, state=st)
            m.add_command(label="Open live saves folder", command=lambda: self.open_folder(self._live_folder()))
        elif kind == "trash":
            m.add_separator()
            m.add_command(label="Open trash folder", command=lambda: self.open_folder(self.m.trash_dir))
        self._popup(m, ev)

    # ================================================================== drag and drop (plain Tk events)
    def _drag_press(self, ev):
        self._drag = None
        if self.table.identify_region(ev.x, ev.y) not in ("cell", "tree"):
            return None
        row = self.table.identify_row(ev.y)
        if not row:
            return None
        self._drag = {"x": ev.x_root, "y": ev.y_root, "row": row, "active": False, "keep": False}
        sel = self.table.selection()
        if row in sel and len(sel) > 1 and not (ev.state & 0x0005):
            self._drag["keep"] = True     # keep the multi-selection for dragging
            return "break"
        return None

    def _drag_motion(self, ev):
        d = self._drag
        if not d:
            return
        if not d["active"]:
            if abs(ev.x_root - d["x"]) + abs(ev.y_root - d["y"]) < 10:
                return
            if not self.selected():
                self._drag = None
                return
            d["active"] = True
            self.table.configure(cursor="hand2")
        target = self._drop_target(ev)
        self.status("Drop on: %s" % (target[2] if target else "(a playthrough, chapter or Inbox in the tree)"))

    def _drop_target(self, ev):
        w = self.root.winfo_containing(ev.x_root, ev.y_root)
        if w is not self.nav:
            return None
        iid = self.nav.identify_row(ev.y_root - self.nav.winfo_rooty())
        kind, key = self.nav_map.get(iid, (None, None))
        if kind == "inbox":
            return ("", "", "Inbox")
        if kind == "pt":
            return (key, "", self._pt_name(key))
        if kind == "ch":
            c = self.m.index.chapter(key)
            return (c["playthrough"], key, "%s / %s" % (self._pt_name(c["playthrough"]), c["name"]))
        return None

    def _drag_release(self, ev):
        d, self._drag = self._drag, None
        try:
            self.table.configure(cursor="")
        except tk.TclError:
            pass
        if not d:
            return
        if not d["active"]:
            if d["keep"]:
                self.table.selection_set(d["row"])
            return
        target = self._drop_target(ev)
        if target is None:
            self.status("Drop cancelled")
            return
        self.move_to([e.folder for e in self.selected()], target[0], target[1])

    # ================================================================== misc
    def _live_folder(self):
        try:
            return self.m.provider()
        except Exception:
            return self.m.saves_root

    def open_folder(self, path):
        try:
            if path and not os.path.exists(path) and path in (self.m.library_dir, self.m.backups_dir,
                                                               self.m.trash_dir, self.m.gui_data):
                os.makedirs(path, exist_ok=True)
            _open_path(path)
        except Exception as e:
            self.error(e, traceback.format_exc())

    def act_copy_path(self):
        p = getattr(self, "_detail_path", "")
        if p:
            self.root.clipboard_clear()
            self.root.clipboard_append(p)
            self.status("Path copied")

    def act_open_selected(self):
        p = getattr(self, "_detail_path", "")
        if p:
            self.open_folder(p)

    def act_settings(self):
        s = self.m.settings
        r = FieldsDialog(self.root, "Settings", [
            ("shared_root", "Shared folder with library\\ and backups\\ (empty = default)", s.get("shared_root")),
            ("larp_data_dir", "larp data folder (empty = LARP_DATA_DIR or %LOCALAPPDATA%\\larp\\data)",
             s.get("larp_data_dir")),
            ("gui_data_root", "GUI data folder (empty = default; needs a restart)", s.get("gui_data_root")),
            ("keep_backups", "Backups to keep", s.get("keep_backups"))]).run()
        if not r:
            return
        try:
            keep = int(r["keep_backups"])
            if keep < 1:
                raise ValueError
        except ValueError:
            return self.error("Backups to keep must be a whole number of at least 1.")
        for k in ("shared_root", "larp_data_dir", "gui_data_root"):
            s.set(k, r[k])
        s.set("keep_backups", keep)
        try:
            s.save()
        except Exception as e:
            return self.error(e, traceback.format_exc())
        self.rescan()

    def act_about(self):
        InfoDialog(self.root, "About", "larp save manager %s\n\nLibrary: %s\nBackups: %s\nLive saves: %s\n"
                   "GUI data: %s\nLog: %s\n\nWorks side by side with saves.ps1 (same library and backups)."
                   % (__version__, self.m.library_dir, self.m.backups_dir, self.m.saves_root,
                      self.m.gui_data, self.m.log_path)).run()

    def on_close(self):
        if self.worker.busy:
            if not messagebox.askyesno("Busy", "An operation is still running. Quit anyway?\n(Quitting in "
                                       "the middle of a write is not recommended.)", default="no",
                                       parent=self.root):
                return
        s = self.m.settings
        try:
            s.set("geometry", self.root.geometry())
            s.set("sash", [self.panes.sashpos(0), self.panes.sashpos(1)])
            s.set("columns", {c: int(self.table.column(c, "width")) for c in COL_IDS})
            s.save()
        except Exception:
            log.exception("could not save settings")
        self.root.destroy()


def main() -> int:
    try:
        root = tk.Tk()
    except tk.TclError as e:
        sys.stderr.write("Cannot open a window: %s\n" % e)
        return 1
    try:
        m = Manager()
        App(root, m)
    except Exception as e:
        log.exception("startup failed")
        try:
            root.withdraw()
            messagebox.showerror("larp save manager", "Could not start:\n%s\n\n%s" % (e, traceback.format_exc()))
        finally:
            root.destroy()
        return 1
    root.mainloop()
    return 0
