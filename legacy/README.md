# Legacy save managers

The save managers Vice Deck grew out of, kept for reference and for anyone who still uses
them. Vice Deck doesn't run or need either one: it reads and writes the same library format
(a save's identity is the SHA-256 of its data blob), so saves archived by either stay
recognised, and **Options & paths → Save-manager library** can copy them in.

| Folder | What it is | Start it with |
|---|---|---|
| `save-manager\` | `saves.ps1`, the PowerShell menu: archive every slot into `library\`, restore a save into its slot (or, experimentally, another slot), zip backups into `backups\`. | `save-manager.cmd` |
| `save-manager-gui\` | The Python/Tk window over the same library and backups, with playthroughs, chapters, tags and save sets (`savemgr\`, `savemgr.py`). Python 3.11+, standard library only. | `save-manager-gui.cmd` |

Both find the game's saves through `LARP_DATA_DIR` when it is set, else
`%LOCALAPPDATA%\larp\data\7952987A\saves`. The GUI shares `library\` and `backups\` with the
`save-manager` folder beside it, and keeps its own data in `save-manager-gui\data\` (made on
first start). Close the game before using either.

Only the program files are here: no saves, libraries, backups, logs or settings.
