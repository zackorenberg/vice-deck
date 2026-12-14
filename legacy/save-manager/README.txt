larp save manager (title 7952987A)

The game has a fixed set of save slots (SARC0000, SARC0001, ...). This tool keeps every
save you ever make in library\ and puts any of them back into a slot when you want it.

Double-click save-manager.cmd for the menu. Close the game first, as the tool refuses to
run while larp.exe is running.

  A  Archive: copies each slot's current save into library\ (only the ones it does not
     have yet). play.cmd does this by itself every time the game exits, such that nothing
     is lost when a slot gets overwritten.
  R  Restore: puts a library save back into the slot it was made in. Before writing, it
     archives every slot and zips the whole saves folder into backups\ (the last 60 are
     kept). The restored save is written as a new version beside the slot's old one, so
     the game picks the new one.
  X  Restore into another slot: EXPERIMENTAL. This rewrites the slot name and number inside
     the save's header. It is untested in game; should the save show as corrupt, restore
     the newest backup zip.
  B  Zip a backup of the saves folder now.

Each save shows its slot, completion %, and title (i.e. the mission it was saved in, with
"(Autosave)" in front of autosaves), as read from the save's own header.

Restoring a backup zip by hand: close the game, rename
  %LOCALAPPDATA%\larp\data\7952987A\saves  to  saves.old
and extract the zip's saves folder in its place.

Command line: powershell -NoProfile -ExecutionPolicy Bypass -File saves.ps1 list
              ... saves.ps1 restore -Id 3            ... saves.ps1 archive -Quiet
Uses LARP_DATA_DIR when set (the portable kit), and otherwise %LOCALAPPDATA%\larp\data.
