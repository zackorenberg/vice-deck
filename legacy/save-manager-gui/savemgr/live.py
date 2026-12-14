"""The live saves folder: discovery (P2), slot reading (P3-P5) and the
low-level verified writes used by the guarded routine in manager.py.

Writes here never decide *what* to write: they receive paths that were
discovered on disk or built with format.container_dir_name from a validated
slot name, and they always stage to a ``.new`` name, verify, then rename.
"""
from __future__ import annotations

import os
import shutil
import time
from dataclasses import dataclass
from typing import Callable, Dict, List, Optional

from . import format as fmt


class LiveError(RuntimeError):
    pass


@dataclass
class Slot:
    name: str                 # SARCxxxx (from the manifest, as saves.ps1)
    slot: int
    container_dir: str
    provider: str
    version: fmt.VersionInfo
    info: Optional[fmt.SaveInfo]
    hash: str


def _dirs_depth(root: str, max_depth: int = 2):
    """Directories under root at depth 0..max_depth (Get-ChildItem -Recurse -Depth 2),
    parents before children, names sorted."""
    level = [root]
    for _ in range(max_depth + 1):
        nxt = []
        for d in level:
            try:
                entries = sorted((e for e in os.scandir(d) if e.is_dir()), key=lambda e: e.name.lower())
            except OSError:
                continue
            for e in entries:
                yield e
                nxt.append(e.path)
        level = nxt


def find_containers(saves_root: str, pred) -> List[str]:
    return [e.path for e in _dirs_depth(saves_root) if pred(e.name)]


def get_slots(saves_root: str) -> List[Slot]:
    """P2/P3: every SARC container with a complete version, sorted by slot."""
    if not os.path.isdir(saves_root):
        raise LiveError("No saves folder at %s" % saves_root)
    return slots_in_dirs(find_containers(saves_root, lambda n: bool(fmt.RE_SARC_CONTAINER.match(n))))


def slots_in_dirs(container_dirs) -> List[Slot]:
    out = []
    for c in container_dirs:
        v = fmt.current_version(c)
        if v is None:
            continue
        b0 = os.path.join(v.dir, "0")
        info = fmt.read_save_info(b0)
        try:
            h = fmt.sha256_file(b0)
        except OSError:
            continue
        name = v.name
        try:
            idx = int(name[4:]) if fmt.RE_SLOT_NAME.match(name) else int(os.path.basename(c)[4:8])
        except ValueError:
            continue
        if not fmt.RE_SLOT_NAME.match(name):
            name = os.path.basename(c)[:8]
        out.append(Slot(name=name, slot=idx, container_dir=c, provider=os.path.dirname(c),
                        version=v, info=info, hash=h))
    out.sort(key=lambda s: s.slot)
    return out


def slots_in_folder(folder: str) -> List[Slot]:
    """SARC containers directly inside a provider-layout folder (a set)."""
    try:
        dirs = sorted(e.path for e in os.scandir(folder)
                      if e.is_dir() and fmt.RE_SARC_CONTAINER.match(e.name))
    except OSError:
        return []
    return slots_in_dirs(dirs)


def get_provider(saves_root: str) -> str:
    """P2: parent of the first SARC container, else of the first Player container."""
    if not os.path.isdir(saves_root):
        raise LiveError("No saves folder at %s" % saves_root)
    for pat in (lambda n: n.upper().startswith("SARC") and len(n) > 8 and n[4:8].isdigit() and n[8] == "~",
                lambda n: n.lower().startswith("player~")):
        found = find_containers(saves_root, pat)
        if found:
            return os.path.dirname(found[0])
    raise LiveError("No save provider folder under %s: start the game once and save." % saves_root)


def list_containers(folder: str) -> Dict[str, str]:
    """All ``<name>~<hash>`` container folders directly inside ``folder``:
    {folder name: full path}."""
    out = {}
    try:
        for e in os.scandir(folder):
            if e.is_dir() and fmt.split_container_dir(e.name):
                out[e.name] = e.path
    except OSError:
        pass
    return out


# --------------------------------------------------------------------------- file helpers
def rename_retry(src: str, dst: str, tries: int = 10, delay: float = 0.3):
    """os.rename with retries (Windows: antivirus / indexer can hold a handle briefly).
    Never overwrites: fails if dst exists."""
    last = None
    for _ in range(tries):
        if os.path.exists(dst):
            raise LiveError("Cannot rename %s: %s already exists" % (src, dst))
        try:
            os.rename(src, dst)
            return
        except PermissionError as e:
            last = e
            time.sleep(delay)
    raise LiveError("Could not rename %s to %s: %s" % (src, dst, last))


def tree_digest(root: str) -> Dict[str, tuple]:
    """{relative path: (size, sha256)} for files; directories map to None."""
    out = {}
    for dp, dns, fns in os.walk(root):
        rel = os.path.relpath(dp, root)
        if rel != ".":
            out[rel.replace(os.sep, "/") + "/"] = None
        for fn in fns:
            p = os.path.join(dp, fn)
            r = os.path.relpath(p, root).replace(os.sep, "/")
            out[r] = (os.path.getsize(p), fmt.sha256_file(p))
    return out


def remove_own_staging(path: str):
    """Remove a staging folder this program created moments ago (never user data)."""
    if path and os.path.isdir(path) and (path.endswith(".new") or ".savemgr-" in os.path.basename(path)
                                         or path.endswith(".partial")):
        shutil.rmtree(path, ignore_errors=True)


# --------------------------------------------------------------------------- version write
@dataclass
class VersionWrite:
    """One new version for one container: files to put into v<N>."""
    container_dir: str        # existing folder, or the one to create (name~fnv)
    files: Dict[str, bytes]   # file name -> content ('0', '1', ..., 'manifest')


def write_version(w: VersionWrite, fail_hook: Optional[Callable[[str], None]] = None) -> int:
    """Write ``files`` as v<max+1>.new, verify sizes + SHA-256, rename to v<max+1>,
    then check that the container's current version is the one written.
    On failure the container is left exactly as it was (own staging removed,
    a container folder created here and left empty is removed)."""
    import hashlib
    cdir = w.container_dir
    base = os.path.basename(cdir)
    if not fmt.container_name_is_valid(base):
        raise LiveError("Container folder name does not match its hash: %s" % base)
    created = False
    if not os.path.isdir(cdir):
        os.makedirs(cdir)
        created = True
    staged = None
    final_written = None
    try:
        n = fmt.highest_version_number(cdir) + 1
        staged = os.path.join(cdir, "v%d.new" % n)
        if os.path.exists(staged):
            staged_existing = staged
            staged = None
            raise LiveError("A half-written %s is in the way: start the game once "
                            "(larp clears it) and retry." % staged_existing)
        os.mkdir(staged)
        for name, data in w.files.items():
            with open(os.path.join(staged, name), "wb") as f:
                f.write(data)
                f.flush()
                os.fsync(f.fileno())
        if fail_hook:
            fail_hook("after-copy")
        for name, data in w.files.items():
            p = os.path.join(staged, name)
            if os.path.getsize(p) != len(data) or fmt.sha256_file(p) != hashlib.sha256(data).hexdigest():
                raise LiveError("Verification failed for %s" % p)
        final = os.path.join(cdir, "v%d" % n)
        rename_retry(staged, final)
        staged = None
        final_written = final
        if fail_hook:
            fail_hook("after-rename")
        cur = fmt.current_version(cdir)
        if cur is None or cur.number != n:
            raise LiveError("After writing, %s is not the current version of %s" % ("v%d" % n, base))
        return n
    except BaseException:
        if final_written and os.path.isdir(final_written):
            # undo our own rename so the container is as before
            back = final_written + ".new"
            try:
                os.rename(final_written, back)
                remove_own_staging(back)
            except OSError:
                pass
        if staged:
            remove_own_staging(staged)
        if created:
            try:
                os.rmdir(cdir)  # only succeeds when empty
            except OSError:
                pass
        raise
