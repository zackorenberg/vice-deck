"""Command line, parity with saves.ps1 (P13) plus index/set commands.

  savemgr.py list | archive [--quiet] | backup | restore --id N [--to-slot K]
  savemgr.py gui                       (default)
  savemgr.py playthroughs | playthrough-add NAME | chapter-add PLAYTHROUGH NAME [--from P --to P]
  savemgr.py tag ID [--playthrough NAME] [--chapter NAME] [--note TEXT] | untag ID
  savemgr.py sets | import-set FOLDER [--name NAME] | save-set NAME | apply-set NAME --yes
"""
from __future__ import annotations

import argparse
import sys

from . import library as lib
from .manager import Manager, ManagerError


def _out(text=""):
    stream = sys.stdout
    if stream is None:
        return
    try:
        stream.write(text + "\n")
    except UnicodeEncodeError:
        stream.write(text.encode("ascii", "replace").decode("ascii") + "\n")


def build_parser():
    p = argparse.ArgumentParser(prog="savemgr", description="larp save manager (7952987A)")
    sub = p.add_subparsers(dest="cmd")
    sub.add_parser("gui", help="open the window (default)")
    sub.add_parser("list", help="the slots as the game sees them, and the library")
    a = sub.add_parser("archive", help="copy every slot's current save into the library (new ones only)")
    a.add_argument("--quiet", "-q", action="store_true")
    sub.add_parser("backup", help="zip the whole saves folder into backups\\")
    r = sub.add_parser("restore", help="put a library save back into its slot")
    r.add_argument("--id", required=True, help="number from `list`, or a unique part of the folder name")
    r.add_argument("--to-slot", type=int, default=None, help="EXPERIMENTAL: into another slot (0..15)")
    sub.add_parser("playthroughs", help="list playthroughs and chapters")
    pa = sub.add_parser("playthrough-add")
    pa.add_argument("name")
    ca = sub.add_parser("chapter-add")
    ca.add_argument("playthrough")
    ca.add_argument("name")
    ca.add_argument("--from", dest="pct_from", type=float, default=None)
    ca.add_argument("--to", dest="pct_to", type=float, default=None)
    t = sub.add_parser("tag", help="tag a library save (id as for restore)")
    t.add_argument("id")
    t.add_argument("--playthrough", default=None)
    t.add_argument("--chapter", default=None)
    t.add_argument("--note", default=None)
    u = sub.add_parser("untag", help="move a library save back to the Inbox")
    u.add_argument("id")
    sub.add_parser("sets", help="list sets")
    i = sub.add_parser("import-set", help="register a provider-layout folder as a set and archive its slots")
    i.add_argument("folder")
    i.add_argument("--name", default="")
    s = sub.add_parser("save-set", help="copy the live saves (all containers) into a new set")
    s.add_argument("name")
    ap = sub.add_parser("apply-set", help="replace the live saves with a set (prints the preview without --yes)")
    ap.add_argument("name")
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--keep-player", action="store_true", help="keep the current Player and Settings containers")
    return p


def _find_pt(m: Manager, name: str) -> str:
    for p in m.index.playthroughs:
        if p["id"] == name or p["name"].lower() == name.lower():
            return p["id"]
    raise ManagerError("No playthrough named %s" % name)


def _find_ch(m: Manager, pid: str, name: str) -> str:
    for c in m.index.chapters:
        if (not pid or c["playthrough"] == pid) and (c["id"] == name or c["name"].lower() == name.lower()):
            return c["id"]
    raise ManagerError("No chapter named %s" % name)


def _print_plan(plan):
    _out(plan.title)
    for r in plan.rows:
        _out("  %-24s %-9s now: %s" % (r.container, r.action, r.current))
        _out("  %-24s %-9s new: %s" % ("", "", r.new))
    for w in plan.warnings:
        _out("! " + w)


def run(argv=None, manager: Manager = None) -> int:
    args = build_parser().parse_args(argv)
    cmd = args.cmd or "gui"
    if cmd == "gui":
        from .gui.app import main as gui_main   # imported only here: tkinter
        return gui_main()
    m = manager or Manager()
    say = _out
    try:
        if cmd == "list":
            for line in m.list_lines():
                _out(line)
        elif cmd == "archive":
            m.archive(say=None if args.quiet else say)
        elif cmd == "backup":
            m.backup(say=say)
        elif cmd == "restore":
            say("Before restoring: archiving every slot and zipping the saves folder ...")
            m.restore(args.id, args.to_slot, say=lambda s: None if s.startswith("Before writing") else say(s))
        elif cmd == "playthroughs":
            for p in m.index.ordered_playthroughs():
                _out("%s  %s" % (p["id"], p["name"]))
                for c in m.index.chapters_of(p["id"]):
                    _out("    %s  %d. %s" % (c["id"], c.get("order", 0), c["name"]))
        elif cmd == "playthrough-add":
            p = m.index.add_playthrough(args.name)
            m.save_index()
            _out("added %s %s" % (p["id"], p["name"]))
        elif cmd == "chapter-add":
            c = m.index.add_chapter(_find_pt(m, args.playthrough), args.name,
                                    pct_from=args.pct_from, pct_to=args.pct_to)
            m.save_index()
            _out("added %s %s" % (c["id"], c["name"]))
        elif cmd in ("tag", "untag"):
            e = lib.resolve(m.library(), args.id)
            if cmd == "untag":
                m.index.assign([e.folder], "", "")
            else:
                cur = m.index.tag(e.folder)
                pid = _find_pt(m, args.playthrough) if args.playthrough else cur["playthrough"]
                cid = _find_ch(m, pid, args.chapter) if args.chapter else (
                    cur["chapter"] if not args.playthrough else "")
                m.index.assign([e.folder], pid, cid)
                if args.note is not None:
                    m.index.set_note(e.folder, args.note)
            m.save_index()
            _out("%s: %s" % (e.folder, m.index.tag(e.folder)))
        elif cmd == "sets":
            for name, path in m.set_folders().items():
                _out("%s  (%s)" % (name, path))
        elif cmd == "import-set":
            res = m.import_set(args.folder, args.name, say=say)
            _out("Registered set. %d new snapshot(s)." % len(res.added))
        elif cmd == "save-set":
            _out("Saved set: %s" % m.save_live_as_set(args.name))
        elif cmd == "apply-set":
            plan = m.plan_apply_set(args.name, keep_player_settings=args.keep_player)
            _print_plan(plan)
            if not args.yes:
                _out("Nothing written. Run again with --yes to apply.")
                return 0
            m.execute_apply_set(plan, say=say)
        return 0
    except Exception as e:  # errors are shown, exit code 1 (as saves.ps1)
        err = sys.stderr or sys.stdout
        if err is not None:
            err.write("%s\n" % e)
        return 1
