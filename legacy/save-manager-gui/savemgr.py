"""larp save manager: entry point.  `savemgr.py` opens the window;
`savemgr.py list|archive [--quiet]|backup|restore --id N [--to-slot K]` work
like saves.ps1.  See README.txt."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))


def _main():
    if sys.stdout is None or sys.stderr is None:   # pythonw: no console
        log = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "console.log"), "a",
                   encoding="utf-8") if os.path.isdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")) else open(os.devnull, "w")
        sys.stdout = sys.stdout or log
        sys.stderr = sys.stderr or log
    from savemgr.cli import run
    return run(sys.argv[1:])


if __name__ == "__main__":
    sys.exit(_main())
