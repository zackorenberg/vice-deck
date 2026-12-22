//! The `_to_delete` folders: what Vice Deck moved there instead of deleting it, how much room
//! that takes, and emptying them for good.
//!
//! Emptying is the one place in Vice Deck that erases files. It takes the names the person was
//! shown, so what has arrived since stays, and it never follows a link out of the folder.
use crate::AppState;
use crate::store::{Config, Root};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub bytes: u64,
    pub folder: bool,
    /// It holds saves: a player's folder, or a saves folder that was replaced.
    pub saves: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bin {
    pub id: String,
    pub path: String,
    /// Emptied from here; the others are shown, and emptied by hand.
    pub can_empty: bool,
    pub bytes: u64,
    /// The largest first.
    pub items: Vec<Item>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Emptied {
    pub bytes: u64,
    /// What couldn't be removed (open in a program, most often).
    pub left: Vec<String>,
}

/// The bins there can be on this PC: id, folder, emptied from here.
fn places(root: &Root, cfg: &Config) -> Vec<(&'static str, PathBuf, bool)> {
    let mut v = vec![("launcher", root.root.join("_to_delete"), true)];
    // An update leaves the files it replaced beside the program.
    if root.exe_dir != root.root {
        v.push(("program", root.exe_dir.join("_to_delete"), true));
    }
    if let Some(d) = crate::dxcache::dir().and_then(|d| Some(d.parent()?.join("_to_delete"))) {
        v.push(("nvidia", d, true));
    }
    // Copies of larp's own saves: on no other list, so they are only shown.
    if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        v.push(("larp", PathBuf::from(d).join("larp").join("_to_delete"), false));
    }
    // Shared with the other PCs.
    if !cfg.sync_folder.trim().is_empty() {
        v.push(("sync", root.resolve(&cfg.sync_folder).join("playthrough-sync").join("_to_delete"), false));
    }
    v
}

fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Bytes under `p`; a link counts as nothing, whatever it leads to.
fn size(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        fs::read_dir(p).map(|d| d.flatten().map(|e| size(&e.path())).sum()).unwrap_or(0)
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}

fn look(id: &str, dir: &Path, can_empty: bool) -> Option<Bin> {
    let mut items: Vec<Item> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| {
            let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            Item {
                bytes: size(&p),
                folder: p.is_dir(),
                saves: name.starts_with("saves-") || p.join("player.json").is_file() || p.join("data").is_dir() && p.join("library").is_dir(),
                name,
            }
        })
        .collect();
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    Some(Bin {
        id: id.into(),
        path: dir.display().to_string(),
        can_empty: can_empty && !is_link(dir),
        bytes: items.iter().map(|i| i.bytes).sum(),
        items,
    })
}

/// Removes `p` and everything in it; what can't go is added to `left`, and the rest goes on.
/// Returns the bytes freed.
fn wipe(p: &Path, left: &mut Vec<String>) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    // The link itself goes, never what it leads to.
    if m.file_type().is_symlink() {
        if fs::remove_file(p).or_else(|_| fs::remove_dir(p)).is_err() {
            left.push(p.display().to_string());
        }
        return 0;
    }
    if m.is_dir() {
        let had = left.len();
        let freed = fs::read_dir(p).map(|d| d.flatten().map(|e| wipe(&e.path(), left)).sum()).unwrap_or(0);
        if fs::remove_dir(p).is_err() && left.len() == had {
            left.push(p.display().to_string());
        }
        return freed;
    }
    let gone = fs::remove_file(p).or_else(|x| {
        let mut rights = m.permissions();
        if !rights.readonly() {
            return Err(x);
        }
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        fs::set_permissions(p, rights)?;
        fs::remove_file(p)
    });
    match gone {
        Ok(()) => m.len(),
        Err(_) => {
            left.push(p.display().to_string());
            0
        }
    }
}

/// Erases `names` from a bin. A name that isn't in it any more is passed over.
fn empty(dir: &Path, names: &[String]) -> Result<Emptied> {
    if dir.file_name().is_none_or(|n| n != "_to_delete") || is_link(dir) {
        bail!(tr!("trash.not_this_folder", path = dir.display()));
    }
    let mut out = Emptied { bytes: 0, left: vec![] };
    // Only what is listed in the folder itself: a name can't lead anywhere else.
    for e in fs::read_dir(dir).with_context(|| tr!("main.folder_not_found", path = dir.display()))?.flatten() {
        if names.iter().any(|n| *n == e.file_name().to_string_lossy()) {
            out.bytes += wipe(&e.path(), &mut out.left);
        }
    }
    Ok(out)
}

type S<'a> = tauri::State<'a, Arc<AppState>>;

async fn work<T: Send + 'static>(st: S<'_>, f: impl FnOnce(&AppState) -> Result<T> + Send + 'static) -> std::result::Result<T, String> {
    let st = st.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(&st).map_err(|x| format!("{x:#}")))
        .await
        .map_err(|x| x.to_string())?
}

/// Every `_to_delete` folder there is, with what is in it.
#[tauri::command]
pub async fn trash_view(st: S<'_>) -> std::result::Result<Vec<Bin>, String> {
    work(st, |st| {
        let cfg = st.cfg.lock().unwrap().clone();
        Ok(places(&st.root, &cfg).iter().filter_map(|(id, d, can)| look(id, d, *can)).collect())
    })
    .await
}

/// Erases these entries of a bin, after the person said so. Not while a layer runs or shaders
/// are prepared: their files may still be open.
#[tauri::command]
pub async fn trash_empty(st: S<'_>, id: String, names: Vec<String>) -> std::result::Result<Emptied, String> {
    work(st, move |st| {
        crate::assert_quiet(st)?;
        crate::no_job(st)?;
        let _busy = st.busy.lock().unwrap();
        let cfg = st.cfg.lock().unwrap().clone();
        let Some((_, dir, _)) = places(&st.root, &cfg).into_iter().find(|(i, _, can)| *i == id && *can) else {
            bail!(tr!("trash.not_this_folder", path = id));
        };
        let r = empty(&dir, &names)?;
        crate::log(&st.root, &format!("emptied {}: {} entries, {} bytes, {} left", dir.display(), names.len(), r.bytes, r.left.len()));
        Ok(r)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, n: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![b'x'; n]).unwrap();
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn it_shows_what_is_there_and_erases_only_what_was_shown() {
        let t = tempfile::tempdir().unwrap();
        let bin = t.path().join("_to_delete");
        assert!(look("launcher", &bin, true).is_none());
        write(&bin.join("mod.dll-1"), 10);
        write(&bin.join("zac-1").join("player.json"), 5);
        write(&bin.join("zac-1").join("deep").join("er").join("a.bin"), 100);
        write(&bin.join("saves-1").join("SGTA60001"), 20);
        write(&t.path().join("keep.txt"), 1);
        let b = look("launcher", &bin, true).unwrap();
        assert_eq!(b.bytes, 135);
        assert_eq!(b.items.iter().map(|i| (i.name.as_str(), i.bytes, i.folder, i.saves)).collect::<Vec<_>>(), [
            ("zac-1", 105, true, true),
            ("saves-1", 20, true, true),
            ("mod.dll-1", 10, false, false),
        ]);

        // Something that came in after the question stays, and a name can't leave the folder.
        write(&bin.join("late"), 3);
        let mut ro = fs::metadata(bin.join("mod.dll-1")).unwrap().permissions();
        ro.set_readonly(true);
        fs::set_permissions(bin.join("mod.dll-1"), ro).unwrap();
        let r = empty(&bin, &names(&["zac-1", "mod.dll-1", "saves-1", "gone", "..\\keep.txt", ".."])).unwrap();
        assert_eq!((r.bytes, r.left.len()), (135, 0));
        assert!(t.path().join("keep.txt").is_file());
        let b = look("launcher", &bin, true).unwrap();
        assert_eq!(b.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["late"]);
    }

    #[test]
    fn only_a_to_delete_folder_can_be_emptied() {
        let t = tempfile::tempdir().unwrap();
        write(&t.path().join("saves").join("a"), 1);
        assert!(empty(&t.path().join("saves"), &names(&["a"])).is_err());
        assert!(t.path().join("saves").join("a").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn links_go_and_what_they_lead_to_stays() {
        let t = tempfile::tempdir().unwrap();
        let (bin, real) = (t.path().join("_to_delete"), t.path().join("real"));
        write(&real.join("save"), 50);
        fs::create_dir_all(bin.join("old")).unwrap();
        // A junction needs no rights of its own.
        let link = |at: &Path, to: &Path| {
            let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap().status.success();
            assert!(ok);
        };
        link(&bin.join("old").join("link"), &real);
        link(&bin.join("link"), &real);
        assert_eq!(look("launcher", &bin, true).unwrap().bytes, 0);
        let r = empty(&bin, &names(&["old", "link"])).unwrap();
        assert!(r.left.is_empty(), "{:?}", r.left);
        assert!(real.join("save").is_file());
        assert_eq!(fs::read_dir(&bin).unwrap().count(), 0);

        // A `_to_delete` that is a link itself is shown, never emptied.
        let two = t.path().join("two");
        fs::create_dir_all(&two).unwrap();
        link(&two.join("_to_delete"), &real);
        assert!(!look("launcher", &two.join("_to_delete"), true).unwrap().can_empty);
        assert!(empty(&two.join("_to_delete"), &names(&["save"])).is_err());
        assert!(real.join("save").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_use_stays_and_the_rest_goes() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let bin = t.path().join("_to_delete");
        write(&bin.join("a").join("open.dll"), 7);
        write(&bin.join("a").join("other.dll"), 9);
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(bin.join("a").join("open.dll")).unwrap();
        let r = empty(&bin, &names(&["a"])).unwrap();
        assert_eq!(r.bytes, 9);
        assert_eq!(r.left.len(), 1, "{:?}", r.left);
        assert!(r.left[0].ends_with("open.dll"));
        drop(held);
        assert_eq!(empty(&bin, &names(&["a"])).unwrap().bytes, 7);
        assert!(!bin.join("a").exists());
    }
}
