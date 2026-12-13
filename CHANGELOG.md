# Changelog

Every build that was handed out has its own version. A new feature raises the middle number, a
fix the last one. Versions before 0.6.1 were given afterwards: those builds still call
themselves 0.1.0 inside (window, VERSION.txt), so tell them apart by commit. Each version is a
git tag (`v0.4.0` …) on its commit.

| Version | Commit | Branch | What changed |
|---|---|---|---|
| 0.6.1 | (this tag) | feature/vodka-tools | MFG-Unlocker launch option (sets `LARP_MFG_UNLOCKER` to `mfg\MFGUnlocker.dll` beside the layer); `get-runtimes.ps1` gets every component by default; fix: a cache folder inside a `.larp-root` tree is only refused for a source build (release and portable layers get a warning); version shown in the window; one version per build (`scripts\bump-version.ps1`, checked by `make-release.ps1`) |
| 0.6.0 | f0f1420 | feature/vodka-tools | Find installs next to the launcher: dialog with every install, progress bar, "one folder further up" switch (off by default) |
| 0.5.0 | 9a36373 | feature/vodka-tools | PC checks, install file check and download scripts, crash explanations, FPS, launch options, shader preparation modes, mods, minimize while playing |
| 0.4.0 | 06cca8a | feature/folder-sync | Chapters from the full mission list; copy saves to the save manager |
| 0.3.1 | 32556e2 | feature/folder-sync | Fix: the run view stops progress work once pipelines are loaded (CPU while playing) |
| 0.3.0 | 9cb19cf | feature/folder-sync | Detect installs from a folder; fixes for the folder picker and save import |
| 0.2.1 | ec91fa7 | feature/folder-sync | README for every feature; release script |
| 0.2.0 | 9e4d012 | feature/folder-sync | Sync a player's saves between PCs through a shared folder |
| 0.1.0 | 4cf1eb3 | main | First version: players, profiles, save archive, launching |
