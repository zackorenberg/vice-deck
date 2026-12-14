# Legacy Save Managers

This folder holds the save managers that Vice Deck grew out of, kept for reference and for anyone who still uses them. Vice Deck neither runs nor requires either one. However, it reads and writes the same library format (i.e. a save's identity is the SHA-256 of its data blob), such that saves archived by either remain recognised, and **Options & paths → Save-manager library** can copy them in.

| Folder | What it is | Start it with |
|---|---|---|
| `save-manager\` | `saves.ps1`, the PowerShell menu, which archives every slot into `library\`, restores a save into its slot (or, experimentally, into another slot), and zips backups into `backups\`. | `save-manager.cmd` |
| `save-manager-gui\` | The Python/Tk window over the same library and backups, with playthroughs, chapters, tags, and save sets (`savemgr\`, `savemgr.py`). It requires Python 3.11+ and uses the standard library only. | `save-manager-gui.cmd` |

Both find the game's saves through `LARP_DATA_DIR` when it is set, and otherwise through `%LOCALAPPDATA%\larp\data\7952987A\saves`. The GUI shares `library\` and `backups\` with the `save-manager` folder beside it, while keeping its own data in `save-manager-gui\data\` (made on first start). Close the game before using either.

Only the program files are included here, i.e. no saves, libraries, backups, logs, or settings.
