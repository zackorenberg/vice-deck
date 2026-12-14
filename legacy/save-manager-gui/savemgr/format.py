"""On-disk save format of larp's XGameSave provider (pure functions).

Reproduces saves.ps1 exactly: FNV-1a-64 container naming, the u32-LE
length-prefixed manifest, the "highest complete v<N>" rule and the plain
0x180-byte header of blob 0.  Also the PowerShell 5.1 ConvertTo-Json layout
used for info.json, so entries written here are byte-compatible.
"""
from __future__ import annotations

import hashlib
import math
import os
import re
import struct
from dataclasses import dataclass, field
from datetime import datetime
from typing import List, Optional

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = 0xFFFFFFFFFFFFFFFF

HEADER_SIZE = 0x180
OFF_TIME = 0x20
OFF_TITLE = 0x28
LEN_TITLE = 0x100
OFF_SLOTNAME = 0x128
LEN_SLOTNAME = 0x20
OFF_PERCENT = 0x158
OFF_SLOTINDEX = 0x15C
MAX_UNIX = 4102444800  # 2100-01-01, as saves.ps1

# PowerShell -match / -replace are case-insensitive by default.
RE_SARC_CONTAINER = re.compile(r"^SARC\d{4}~[0-9a-f]{16}$", re.I | re.A)
RE_ANY_CONTAINER = re.compile(r"^(?P<name>.+)~(?P<hash>[0-9a-f]{16})$", re.I)
RE_SLOT_NAME = re.compile(r"^SARC\d{4}$", re.A)
RE_VERSION = re.compile(r"^v[1-9][0-9]*$", re.I)
RE_VERSION_OR_NEW = re.compile(r"^v([1-9][0-9]*)(\.new)?$", re.I)
RE_PREFIX = re.compile(r"^\((Autosave|Quicksave|Checkpoint)\)\s*", re.I)
RE_AUTOSAVE = re.compile(r"^\(Autosave\)", re.I)


# --------------------------------------------------------------------------- naming
def fnv1a64(name: str) -> int:
    """FNV-1a 64-bit over the UTF-8 bytes of ``name`` (as larp and saves.ps1)."""
    h = FNV_OFFSET
    for b in name.encode("utf-8"):
        h = ((h ^ b) * FNV_PRIME) & MASK64
    return h


def container_dir_name(name: str) -> str:
    """``SARC0000`` -> ``SARC0000~f3a9b4e1a0576c96``."""
    return "%s~%016x" % (name, fnv1a64(name))


def split_container_dir(dirname: str):
    """Return (name, hash_hex) for a container folder name, or None."""
    m = RE_ANY_CONTAINER.match(dirname)
    if not m:
        return None
    return m.group("name"), m.group("hash").lower()


def container_name_is_valid(dirname: str) -> bool:
    """True when the folder name's hash part equals FNV-1a-64 of its name part."""
    parts = split_container_dir(dirname)
    if not parts:
        return False
    return "%016x" % fnv1a64(parts[0]) == parts[1]


def slot_name(index: int) -> str:
    if not isinstance(index, int) or index < 0 or index > 9999:
        raise ValueError("slot index out of range: %r" % (index,))
    return "SARC%04d" % index


# --------------------------------------------------------------------------- manifest
def parse_manifest(data: bytes) -> Optional[List[str]]:
    """u32-LE length-prefixed UTF-8 strings; None when malformed or < 2 strings."""
    out = []
    i = 0
    n_bytes = len(data)
    while i + 4 <= n_bytes:
        (n,) = struct.unpack_from("<I", data, i)
        i += 4
        if i + n > n_bytes:
            return None
        out.append(data[i:i + n].decode("utf-8", errors="replace"))
        i += n
    if len(out) < 2:
        return None
    return out


def read_manifest(path: str) -> Optional[List[str]]:
    try:
        with open(path, "rb") as f:
            return parse_manifest(f.read())
    except OSError:
        return None


def build_manifest(strings: List[str]) -> bytes:
    parts = []
    for s in strings:
        b = s.encode("utf-8")
        parts.append(struct.pack("<I", len(b)))
        parts.append(b)
    return b"".join(parts)


# --------------------------------------------------------------------------- versions
@dataclass
class VersionInfo:
    dir: str
    number: int
    name: str          # container name from the manifest (e.g. SARC0003)
    display: str
    blobs: List[str] = field(default_factory=list)


def _list_dir(path: str):
    try:
        return list(os.scandir(path))
    except OSError:
        return []


def current_version(container_dir: str) -> Optional[VersionInfo]:
    """Highest ``v<N>`` folder (no .new) whose manifest parses and whose blob
    files 0..count-3 all exist (Get-CurrentVersion in saves.ps1)."""
    versions = [e for e in _list_dir(container_dir) if e.is_dir() and RE_VERSION.match(e.name)]
    versions.sort(key=lambda e: int(e.name[1:]), reverse=True)
    for v in versions:
        m = os.path.join(v.path, "manifest")
        if not os.path.isfile(m):
            continue
        names = read_manifest(m)
        if names is None:
            continue
        nblobs = len(names) - 2
        if all(os.path.isfile(os.path.join(v.path, str(i))) for i in range(nblobs)):
            return VersionInfo(dir=v.path, number=int(v.name[1:]), name=names[0],
                               display=names[1], blobs=list(names[2:]))
    return None


def highest_version_number(container_dir: str) -> int:
    """Max N over entries named v<N> or v<N>.new (0 when none / no folder)."""
    mx = 0
    for e in _list_dir(container_dir):
        m = RE_VERSION_OR_NEW.match(e.name)
        if m:
            mx = max(mx, int(m.group(1)))
    return mx


# --------------------------------------------------------------------------- header
@dataclass
class SaveInfo:
    title: str
    mission: str
    autosave: bool
    slot_name: str
    slot_index: int
    percent: Optional[float]   # float32 value, or None (NaN / out of 0..100)
    saved: Optional[datetime]  # local naive time, or None
    unix: int
    size: int


def _ascii_net(b: bytes) -> str:
    # .NET ASCII decoding turns bytes > 0x7F into '?'
    return "".join(chr(c) if c < 0x80 else "?" for c in b)


def parse_header(h: bytes, size: Optional[int] = None) -> Optional[SaveInfo]:
    if len(h) < HEADER_SIZE or h[0:4] != b"ASAV":
        return None
    title = h[OFF_TITLE:OFF_TITLE + LEN_TITLE].decode("utf-16-le", errors="replace").split("\0")[0]
    sname = _ascii_net(h[OFF_SLOTNAME:OFF_SLOTNAME + LEN_SLOTNAME]).split("\0")[0]
    (pct,) = struct.unpack_from("<f", h, OFF_PERCENT)
    if math.isnan(pct) or pct < 0 or pct > 100:
        pct = None
    (secs,) = struct.unpack_from("<q", h, OFF_TIME)
    saved = None
    if 0 < secs < MAX_UNIX:
        try:
            saved = datetime.fromtimestamp(secs)
        except (OverflowError, OSError, ValueError):
            saved = None
    (idx,) = struct.unpack_from("<I", h, OFF_SLOTINDEX)
    mission = RE_PREFIX.sub("", title, count=1)
    return SaveInfo(title=title, mission=mission, autosave=bool(RE_AUTOSAVE.match(title)),
                    slot_name=sname, slot_index=idx, percent=pct, saved=saved, unix=secs,
                    size=size if size is not None else len(h))


def read_save_info(blob0: str) -> Optional[SaveInfo]:
    try:
        with open(blob0, "rb") as f:
            h = f.read(HEADER_SIZE)
            size = os.fstat(f.fileno()).st_size
    except OSError:
        return None
    return parse_header(h, size)


def patch_header_slot(data: bytes, target: str, index: int) -> bytes:
    """Cross-slot rewrite exactly as saves.ps1 -ToSlot: zero 0x128..0x147, write
    the ASCII slot name, write the index as u32-LE at 0x15c. Nothing else."""
    if len(data) < HEADER_SIZE:
        raise ValueError("blob 0 is shorter than its header")
    nb = target.encode("ascii")
    if len(nb) > LEN_SLOTNAME:
        raise ValueError("slot name too long")
    b = bytearray(data)
    b[OFF_SLOTNAME:OFF_SLOTNAME + LEN_SLOTNAME] = b"\0" * LEN_SLOTNAME
    b[OFF_SLOTNAME:OFF_SLOTNAME + len(nb)] = nb
    struct.pack_into("<I", b, OFF_SLOTINDEX, index)
    return bytes(b)


# --------------------------------------------------------------------------- hashing
def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


# --------------------------------------------------------------------------- display
def _net_round1(p: float) -> str:
    # .NET Framework formats a double from its 15-significant-digit form and
    # rounds half away from zero.
    from decimal import Decimal, ROUND_HALF_UP
    d = Decimal("%.15g" % p).quantize(Decimal("0.1"), rounding=ROUND_HALF_UP)
    return "{:,.1f}".format(d)


def format_pct(p) -> str:
    """'{0,5:N1}%' from saves.ps1 (invariant '.' decimal), '   ?  ' for null."""
    if p is None:
        return "   ?  "
    return "%5s%%" % _net_round1(float(p))


def format_when(dt: Optional[datetime]) -> str:
    return dt.strftime("%Y-%m-%d %H:%M") if dt else ""


def iso_s(dt: datetime) -> str:
    """.NET ToString('s')."""
    return dt.strftime("%Y-%m-%dT%H:%M:%S")


def parse_iso(s) -> Optional[datetime]:
    if not isinstance(s, str) or not s:
        return None
    try:
        return datetime.fromisoformat(s.strip().replace("Z", "+00:00")).replace(tzinfo=None)
    except ValueError:
        return None


# --------------------------------------------------------------------------- PS JSON
def format_single(x: float) -> str:
    """.NET Framework Single 'R' formatting as ConvertTo-Json prints a [single]:
    7 significant digits if that round-trips through float32, else 9."""
    if math.isnan(x) or math.isinf(x):
        return "null"
    f32 = struct.unpack("<f", struct.pack("<f", x))[0]
    for prec in (7, 9):
        s = "%.*g" % (prec, f32)
        if struct.unpack("<f", struct.pack("<f", float(s)))[0] == f32 or prec == 9:
            if "e" in s:
                # .NET writes E+XX; keep it simple and valid JSON
                s = repr(float(s))
            return s
    return repr(f32)


def _ps_escape(s: str) -> str:
    out = ['"']
    for ch in s:
        o = ord(ch)
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif ch == "\b":
            out.append("\\b")
        elif ch == "\f":
            out.append("\\f")
        elif o < 0x20 or ch in "<>'&":
            out.append("\\u%04x" % o)
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


class Single(float):
    """Marks a float that PowerShell held as [single]."""


def _ps_value(v, col: int) -> str:
    if v is None:
        return "null"
    if v is True:
        return "true"
    if v is False:
        return "false"
    if isinstance(v, Single):
        return format_single(v)
    if isinstance(v, int):
        return str(v)
    if isinstance(v, float):
        return repr(v)
    if isinstance(v, str):
        return _ps_escape(v)
    if isinstance(v, (list, tuple)):
        if not v:
            return "[\r\n\r\n" + " " * col + "]"
        inner = ",\r\n".join(" " * (col + 4) + _ps_value(x, col + 4) for x in v)
        return "[\r\n" + inner + "\r\n" + " " * col + "]"
    raise TypeError("unsupported JSON value %r" % (v,))


def ps_json_dumps(obj: dict) -> str:
    """Flat object in PowerShell 5.1 ConvertTo-Json layout (CRLF, 4-space
    indent, two spaces after the colon, nested arrays aligned under '[')."""
    lines = []
    for k, v in obj.items():
        key = _ps_escape(k) + ":  "
        lines.append("    " + key + _ps_value(v, 4 + len(key)))
    return "{\r\n" + ",\r\n".join(lines) + "\r\n}"


def info_json_bytes(info: dict) -> bytes:
    """info.json exactly as `ConvertTo-Json | Set-Content -Encoding UTF8` writes it
    in Windows PowerShell 5.1: UTF-8 with BOM, trailing CRLF."""
    return b"\xef\xbb\xbf" + (ps_json_dumps(info) + "\r\n").encode("utf-8")
