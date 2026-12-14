"""Modal dialogs (plain tkinter/ttk widgets only)."""
from __future__ import annotations

import gc
import tkinter as tk
from tkinter import colorchooser, ttk


class _Modal(tk.Toplevel):
    def __init__(self, parent, title):
        super().__init__(parent)
        self.withdraw()
        self.title(title)
        self.transient(parent)
        self.resizable(True, True)
        self.result = None
        self.protocol("WM_DELETE_WINDOW", self.cancel)
        self.bind("<Escape>", lambda e: self.cancel())

    def show(self, focus=None):
        self.update_idletasks()
        p = self.master
        try:
            x = p.winfo_rootx() + max(0, (p.winfo_width() - self.winfo_reqwidth()) // 2)
            y = p.winfo_rooty() + max(0, (p.winfo_height() - self.winfo_reqheight()) // 3)
            self.geometry("+%d+%d" % (x, y))
        except tk.TclError:
            pass
        self.deiconify()
        self.lift()
        try:
            self.grab_set()
        except tk.TclError:
            pass
        if focus is not None:
            focus.focus_set()
        self.wait_window(self)
        # Collect the dialog's Tk variables here, on the Tk thread; otherwise a
        # later garbage collection on a worker thread prints Tcl errors.
        gc.collect()
        return self.result

    def cancel(self):
        self.result = None
        self.destroy()


class ErrorDialog(_Modal):
    """Error with technical detail and a Copy button."""

    def __init__(self, parent, message, detail=""):
        super().__init__(parent, "Error")
        frm = ttk.Frame(self, padding=10)
        frm.pack(fill="both", expand=True)
        ttk.Label(frm, text=message, wraplength=560, justify="left").pack(anchor="w")
        self.detail = detail or message
        txt = tk.Text(frm, height=10, width=80, wrap="none")
        txt.insert("1.0", self.detail)
        txt.configure(state="disabled")
        txt.pack(fill="both", expand=True, pady=(8, 8))
        bar = ttk.Frame(frm)
        bar.pack(fill="x")
        ttk.Button(bar, text="Copy", command=self.copy).pack(side="left")
        ok = ttk.Button(bar, text="Close", command=self.cancel)
        ok.pack(side="right")
        self._ok = ok

    def copy(self):
        self.clipboard_clear()
        self.clipboard_append(self.detail)

    def run(self):
        return self.show(self._ok)


class PreviewDialog(_Modal):
    """What will be replaced and what will be written.  Default focus: Cancel.
    For experimental plans a checkbox must be ticked before Confirm works."""

    def __init__(self, parent, plan, extra_check_text=""):
        super().__init__(parent, "Preview: " + plan.title)
        self.plan = plan
        frm = ttk.Frame(self, padding=10)
        frm.pack(fill="both", expand=True)
        ttk.Label(frm, text=plan.title, font=("Segoe UI", 10, "bold")).pack(anchor="w")
        if plan.experimental:
            ttk.Label(frm, text="EXPERIMENTAL", foreground="#b00000",
                      font=("Segoe UI", 10, "bold")).pack(anchor="w", pady=(4, 0))
        for w in plan.warnings:
            ttk.Label(frm, text="Warning: " + w, wraplength=760, justify="left").pack(anchor="w", pady=(4, 0))
        ttk.Label(frm, text="Before writing, every slot is archived and the saves folder is zipped "
                            "into backups\\.", wraplength=760, justify="left").pack(anchor="w", pady=(4, 6))
        cols = ("container", "action", "current", "new")
        box = ttk.Frame(frm)
        box.pack(fill="both", expand=True)
        tv = ttk.Treeview(box, columns=cols, show="headings", height=min(18, max(4, len(plan.rows))))
        for c, t, w in (("container", "Slot / container", 150), ("action", "Action", 80),
                        ("current", "Now in the game", 330), ("new", "Will be written", 330)):
            tv.heading(c, text=t)
            tv.column(c, width=w, stretch=(c in ("current", "new")))
        for r in plan.rows:
            tv.insert("", "end", values=(r.container, r.action, r.current, r.new))
        sb = ttk.Scrollbar(box, orient="vertical", command=tv.yview)
        tv.configure(yscrollcommand=sb.set)
        tv.pack(side="left", fill="both", expand=True)
        sb.pack(side="right", fill="y")
        self.ack = tk.BooleanVar(value=not plan.experimental)
        if plan.experimental or extra_check_text:
            self.ack.set(False)
            ttk.Checkbutton(frm, variable=self.ack, command=self._update,
                            text=extra_check_text or "I understand this is experimental and the game may "
                                                     "reject the save (the backup zip is the fallback).").pack(anchor="w", pady=(6, 0))
        bar = ttk.Frame(frm)
        bar.pack(fill="x", pady=(10, 0))
        self.cancel_btn = ttk.Button(bar, text="Cancel", command=self.cancel, default="active")
        self.cancel_btn.pack(side="right")
        self.ok_btn = ttk.Button(bar, text="Confirm", command=self.confirm)
        self.ok_btn.pack(side="right", padx=(0, 6))
        self.cancel_btn.bind("<Return>", lambda e: self.cancel())
        self.ok_btn.bind("<Return>", lambda e: self.confirm())
        self._update()

    def _update(self):
        self.ok_btn.configure(state=("normal" if self.ack.get() else "disabled"))

    def confirm(self):
        if not self.ack.get():
            return
        self.result = True
        self.destroy()

    def run(self):
        return bool(self.show(self.cancel_btn))


class TagDialog(_Modal):
    """Choose a playthrough and chapter (or Inbox) for the selected saves."""

    INBOX = "(Inbox: no playthrough)"
    NONE_CH = "(no chapter)"

    def __init__(self, parent, index, count, current=None, suggestion=None):
        super().__init__(parent, "Tag %d save(s)" % count)
        self.index = index
        self.pts = index.ordered_playthroughs()
        frm = ttk.Frame(self, padding=10)
        frm.pack(fill="both", expand=True)
        ttk.Label(frm, text="Playthrough").grid(row=0, column=0, sticky="w")
        self.pt_var = tk.StringVar()
        self.pt_cb = ttk.Combobox(frm, textvariable=self.pt_var, state="readonly", width=40,
                                  values=[self.INBOX] + [p["name"] for p in self.pts])
        self.pt_cb.grid(row=0, column=1, sticky="ew", pady=2)
        ttk.Label(frm, text="Chapter").grid(row=1, column=0, sticky="w")
        self.ch_var = tk.StringVar()
        self.ch_cb = ttk.Combobox(frm, textvariable=self.ch_var, state="readonly", width=40)
        self.ch_cb.grid(row=1, column=1, sticky="ew", pady=2)
        self.pt_cb.bind("<<ComboboxSelected>>", lambda e: self._fill_chapters())
        self.suggestion = suggestion
        if suggestion:
            ch = index.chapter(suggestion["chapter"])
            pt = index.playthrough(ch["playthrough"]) if ch else None
            if ch and pt:
                ttk.Label(frm, text="Suggestion: %s / %s (%s)" % (pt["name"], ch["name"], suggestion["reason"]),
                          wraplength=420).grid(row=2, column=0, columnspan=2, sticky="w", pady=(6, 0))
                ttk.Button(frm, text="Use suggestion",
                           command=lambda: self._select(pt["id"], ch["id"])).grid(row=3, column=1, sticky="e")
        bar = ttk.Frame(frm)
        bar.grid(row=4, column=0, columnspan=2, sticky="ew", pady=(10, 0))
        self.cancel_btn = ttk.Button(bar, text="Cancel", command=self.cancel)
        self.cancel_btn.pack(side="right")
        ttk.Button(bar, text="OK", command=self.ok).pack(side="right", padx=(0, 6))
        frm.columnconfigure(1, weight=1)
        cur = current or {}
        self._select(cur.get("playthrough", ""), cur.get("chapter", ""))

    def _select(self, pid, cid):
        p = self.index.playthrough(pid) if pid else None
        self.pt_var.set(p["name"] if p else self.INBOX)
        self._fill_chapters()
        c = self.index.chapter(cid) if cid else None
        self.ch_var.set(c["name"] if c else self.NONE_CH)

    def _pid(self):
        name = self.pt_var.get()
        return next((p["id"] for p in self.pts if p["name"] == name), "")

    def _fill_chapters(self):
        pid = self._pid()
        chs = self.index.chapters_of(pid) if pid else []
        self._chs = chs
        self.ch_cb.configure(values=[self.NONE_CH] + [c["name"] for c in chs],
                             state=("readonly" if pid else "disabled"))
        self.ch_var.set(self.NONE_CH)

    def ok(self):
        pid = self._pid()
        cid = next((c["id"] for c in self._chs if c["name"] == self.ch_var.get()), "") if pid else ""
        self.result = (pid, cid)
        self.destroy()

    def run(self):
        return self.show(self.pt_cb)


class FieldsDialog(_Modal):
    """Small form: list of (key, label, initial).  Returns {key: text}.
    A key named 'color' gets a 'Pick...' button."""

    def __init__(self, parent, title, fields):
        super().__init__(parent, title)
        frm = ttk.Frame(self, padding=10)
        frm.pack(fill="both", expand=True)
        self.vars = {}
        first = None
        for r, (key, label, init) in enumerate(fields):
            ttk.Label(frm, text=label).grid(row=r, column=0, sticky="w", pady=2)
            v = tk.StringVar(value="" if init is None else str(init))
            e = ttk.Entry(frm, textvariable=v, width=44)
            e.grid(row=r, column=1, sticky="ew", pady=2)
            if key == "color":
                ttk.Button(frm, text="Pick...", command=lambda v=v: self._pick(v)).grid(row=r, column=2, padx=(4, 0))
            self.vars[key] = v
            first = first or e
        bar = ttk.Frame(frm)
        bar.grid(row=len(fields), column=0, columnspan=3, sticky="ew", pady=(10, 0))
        ttk.Button(bar, text="Cancel", command=self.cancel).pack(side="right")
        ttk.Button(bar, text="OK", command=self.ok).pack(side="right", padx=(0, 6))
        frm.columnconfigure(1, weight=1)
        self.bind("<Return>", lambda e: self.ok())
        self._first = first

    def _pick(self, var):
        init = var.get() if var.get().startswith("#") and len(var.get()) == 7 else None
        rgb, hexv = colorchooser.askcolor(color=init, parent=self)
        if hexv:
            var.set(hexv)

    def ok(self):
        self.result = {k: v.get().strip() for k, v in self.vars.items()}
        self.destroy()

    def run(self):
        return self.show(self._first)


class ChoiceDialog(_Modal):
    """Pick one item from a list (with optional checkbox).  Returns (index, checked)."""

    def __init__(self, parent, title, text, items, preselect=0, check_text="", check_default=False):
        super().__init__(parent, title)
        frm = ttk.Frame(self, padding=10)
        frm.pack(fill="both", expand=True)
        ttk.Label(frm, text=text, wraplength=520, justify="left").pack(anchor="w")
        box = ttk.Frame(frm)
        box.pack(fill="both", expand=True, pady=6)
        self.lb = tk.Listbox(box, height=min(16, max(4, len(items))), width=70, exportselection=False)
        sb = ttk.Scrollbar(box, orient="vertical", command=self.lb.yview)
        self.lb.configure(yscrollcommand=sb.set)
        self.lb.pack(side="left", fill="both", expand=True)
        sb.pack(side="right", fill="y")
        for it in items:
            self.lb.insert("end", it)
        if items:
            i = min(max(0, preselect), len(items) - 1)
            self.lb.selection_set(i)
            self.lb.see(i)
        self.check = tk.BooleanVar(value=check_default)
        if check_text:
            ttk.Checkbutton(frm, text=check_text, variable=self.check).pack(anchor="w")
        bar = ttk.Frame(frm)
        bar.pack(fill="x", pady=(8, 0))
        self.cancel_btn = ttk.Button(bar, text="Cancel", command=self.cancel)
        self.cancel_btn.pack(side="right")
        ttk.Button(bar, text="OK", command=self.ok).pack(side="right", padx=(0, 6))
        self.lb.bind("<Double-Button-1>", lambda e: self.ok())

    def ok(self):
        sel = self.lb.curselection()
        if not sel:
            return
        self.result = (int(sel[0]), bool(self.check.get()))
        self.destroy()

    def run(self):
        return self.show(self.lb)


class InfoDialog(_Modal):
    """Read-only multi-line text (operation output, About)."""

    def __init__(self, parent, title, text):
        super().__init__(parent, title)
        frm = ttk.Frame(self, padding=10)
        frm.pack(fill="both", expand=True)
        txt = tk.Text(frm, height=min(24, max(6, text.count("\n") + 2)), width=100, wrap="none")
        txt.insert("1.0", text)
        txt.configure(state="disabled")
        txt.pack(fill="both", expand=True)
        b = ttk.Button(frm, text="Close", command=self.cancel)
        b.pack(anchor="e", pady=(8, 0))
        self._b = b

    def run(self):
        return self.show(self._b)
