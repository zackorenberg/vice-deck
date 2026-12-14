larp save manager (title 7952987A)

The game has a fixed set of save slots (SARC0000, SARC0001, ...). This keeps every
save you ever make in library\ and puts any of them back into a slot when you want it.

Double-click save-manager.cmd for the menu. Close the game first: it refuses to run while
larp.exe runs.

  A  Archive: copies each slot's current save into library\ (only ones it does not have yet).
     play.cmd does this by itself every time the game exits, so nothing is ever lost when a
     slot gets overwritten.
  R  Restore: puts a library save back into the slot it was made in. Before it writes,
     it archives every slot and zips the whole saves folder into backups\ (last 60 kept).
     The slot's old save is a new version beside the old one, so the game picks the new one.
  X  Restore into another slot: EXPERIMENTAL. Rewrites the slot name and number inside the
     save's header. Untested in game: if it shows as corrupt, restore the newest backup zip.
  B  Zip a backup of the saves folder now.

Each save shows its slot, completion % and title (the mission it was saved in, with
"(Autosave)" in front of autosaves), read from the save's own header.

Restoring a backup zip by hand: close the game, rename
  %LOCALAPPDATA%\larp\data\7952987A\saves  to  saves.old
and extract the zip's saves folder in its place.

Command line: powershell -NoProfile -ExecutionPolicy Bypass -File saves.ps1 list
              ... saves.ps1 restore -Id 3            ... saves.ps1 archive -Quiet
Uses LARP_DATA_DIR when set (the portable kit), else %LOCALAPPDATA%\larp\data.
