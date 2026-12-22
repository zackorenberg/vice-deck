//! A new layer from the release zip someone downloaded: the zip is looked through first, then
//! unpacked into a folder of its own. Finding the layer in that folder is `detect`'s work.
use crate::kinds::Kinds;
use crate::zips;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Contents {
    /// The layers' exes in it.
    pub exes: Vec<String>,
    pub files: usize,
    pub bytes: u64,
    /// Where it would go: the folder that holds imported layers, and the new folder's name.
    pub folder: String,
    pub name: String,
}

/// Folders of a layer's own that an exe is in: not a wrapper around the layer.
const INNER: [&str; 3] = ["bin", "dist", "target"];

/// The folder every file of the zip is in, when there is one.
fn wrapper(files: &[PathBuf]) -> Option<PathBuf> {
    let first = files.first()?.components().next()?;
    let name = first.as_os_str().to_string_lossy().to_lowercase();
    let all = files.iter().all(|f| f.components().next() == Some(first) && f.components().count() > 1);
    (all && !INNER.contains(&name.as_str())).then(|| PathBuf::from(first.as_os_str()))
}

/// The zip's file name without `.zip` and a browser's ` (1)`.
fn zip_name(zip: &Path) -> String {
    let s = zip.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    static COPY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\s*\(\d+\)$").unwrap());
    COPY.replace(&s, "").trim().to_string()
}

fn files_in(zip: &Path) -> Result<(Vec<PathBuf>, u64)> {
    let mut z = zips::open(zip)?;
    let (mut files, mut bytes) = (vec![], 0);
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
        if let Some(p) = zips::safe_path(&f).filter(|_| !f.is_dir()) {
            files.push(p);
            bytes += f.size();
        }
    }
    Ok((files, bytes))
}

/// Looks through the zip without unpacking it. `folder`: where imported layers go.
pub fn inspect(kinds: &Kinds, zip: &Path, folder: &Path) -> Result<Contents> {
    let (files, bytes) = files_in(zip)?;
    let names = crate::recognise::exe_names(kinds);
    let name_of = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let exes: Vec<String> = files.iter().filter(|p| names.contains(&name_of(p))).map(|p| p.display().to_string()).collect();
    if exes.is_empty() {
        if files.iter().any(|p| name_of(p) == "cargo.toml") {
            bail!(tr!("layerzip.source_code", path = zip.display()));
        }
        bail!(tr!("layerzip.no_layer", path = zip.display()));
    }
    // The name that tells the version, since releases of one layer often share the other.
    let zip_name = zip_name(zip);
    let name = match wrapper(&files).map(|w| w.display().to_string()) {
        Some(w) if crate::kinds::parse_ver(&w).is_some() || crate::kinds::parse_ver(&zip_name).is_none() => w,
        _ => zip_name,
    };
    let name = (1..)
        .map(|n| if n == 1 { name.clone() } else { format!("{name} ({n})") })
        .find(|n| !folder.join(n).exists())
        .unwrap();
    Ok(Contents { exes, files: files.len(), bytes, folder: folder.display().to_string(), name })
}

/// Unpacks the zip into the new folder `folder\name`, without the folder it is wrapped in.
/// `progress`: bytes written and in all, and the file. A failed one is taken away again.
pub fn unpack(zip: &Path, folder: &Path, name: &str, mut progress: impl FnMut(u64, u64, &Path)) -> Result<PathBuf> {
    let name = name.trim();
    let one_part = matches!(Path::new(name).components().collect::<Vec<_>>()[..], [Component::Normal(_)]);
    if !one_part || name.ends_with('.') || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) {
        bail!(tr!("layerzip.bad_name", name = name));
    }
    if !folder.is_absolute() {
        bail!(tr!("layerzip.whole_path", path = folder.display()));
    }
    let to = folder.join(name);
    if to.exists() {
        bail!(tr!("layerzip.already_there", path = to.display()));
    }
    let (files, total) = files_in(zip)?;
    let top = wrapper(&files);
    fs::create_dir_all(folder).with_context(|| tr!("io.creating", path = folder.display()))?;
    // Fails when it exists: only a folder made here is ever taken away.
    fs::create_dir(&to).with_context(|| tr!("io.creating", path = to.display()))?;
    let inner = |p: &Path| match &top {
        Some(t) => p.strip_prefix(t).ok().filter(|r| !r.as_os_str().is_empty()).map(Path::to_path_buf),
        None => Some(p.to_path_buf()),
    };
    if let Err(e) = zips::open(zip).and_then(|mut z| zips::unpack(&mut z, &to, inner, |n, f| progress(n, total, f))) {
        let _ = fs::remove_dir_all(&to);
        return Err(e);
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(dir: &Path, name: &str, files: &str) -> PathBuf {
        let p = dir.join(name);
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        for f in files.split_whitespace() {
            z.start_file(f, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();
        p
    }

    #[test]
    fn release_zips_become_layers() {
        let t = tempfile::tempdir().unwrap();
        let (kinds, into) = (Kinds::built_in(), t.path().join("layers"));
        // (zip, files, the folder's name, type, the layer's name)
        for (zip, files, name, kind) in [
            ("vodka-win64 (1).zip", "vodka.exe shader-replace/a.bin scripts/x.ps1", "vodka-win64", "vodka"),
            ("LMB.zip", "LarpMoreBetter-0.8.1/recomplauncher.json LarpMoreBetter-0.8.1/bin/larp.exe", "LarpMoreBetter-0.8.1", "larp-more-better"),
            ("larp-1.3.0.zip", "Larp\\bin\\larp.exe Larp\\configure.cmd Larp\\..\\..\\out.txt Larp\\a.txt:b", "larp-1.3.0", "larp"),
            ("larp-1.4.0.zip", "bin/larp.exe bin/shader-replace/a.bin", "larp-1.4.0", "larp"),
        ] {
            let z = zip_of(t.path(), zip, files);
            let c = inspect(&kinds, &z, &into).unwrap();
            assert_eq!((c.name.as_str(), c.exes.len()), (name, 1));
            let mut last = 0;
            let dir = unpack(&z, &into, &c.name, |n, total, _| {
                assert!(n >= last && n < total);
                last = n;
            })
            .unwrap();
            let found = crate::detect::detect(&kinds, &dir);
            assert_eq!(found.len(), 1, "{zip}");
            assert_eq!((found[0].install.kind.as_str(), found[0].layout.as_str()), (kind, "release"), "{zip}");
            assert!(Path::new(&found[0].install.exe).starts_with(&dir));
            // Again: a new name, and never over what is there.
            assert_eq!(inspect(&kinds, &z, &into).unwrap().name, format!("{name} (2)"));
            assert!(unpack(&z, &into, name, |_, _, _| ()).is_err() && dir.is_dir());
        }
        let mut made: Vec<_> = fs::read_dir(&into).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        made.sort();
        assert_eq!(made, ["LarpMoreBetter-0.8.1", "larp-1.3.0", "larp-1.4.0", "vodka-win64"], "nothing climbs out");
        assert!(!t.path().join("out.txt").exists());
    }

    /// The real zips named in VD_REAL_ZIPS (`;` between them), unpacked into a temporary folder.
    #[test]
    fn real_zips() {
        let Ok(zips) = std::env::var("VD_REAL_ZIPS") else { return };
        let (t, kinds) = (tempfile::tempdir().unwrap(), Kinds::built_in());
        for z in zips.split(';').map(Path::new) {
            let c = match inspect(&kinds, z, t.path()) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("{} -> {e}", z.display());
                    continue;
                }
            };
            let dir = unpack(z, t.path(), &c.name, |_, _, _| ()).unwrap();
            for d in crate::detect::detect(&kinds, &dir) {
                eprintln!("{} -> {c:?}\n  {} {} {} maybe {:?}", z.display(), d.install.kind, d.install.name, d.layout, d.maybe);
            }
        }
    }

    #[test]
    fn what_cannot_be_imported_leaves_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (kinds, into) = (Kinds::built_in(), t.path().join("layers"));
        let said = |z: &Path| inspect(&kinds, z, &into).unwrap_err().to_string();
        assert_eq!(said(&zip_of(t.path(), "a.zip", "note.txt")), tr!("layerzip.no_layer", path = t.path().join("a.zip").display()));
        assert!(said(&zip_of(t.path(), "src.zip", "vodka-main/Cargo.toml")).contains(&*tr!("layerzip.source_code", path = t.path().join("src.zip").display())));
        fs::write(t.path().join("b.zip"), "no zip").unwrap();
        inspect(&kinds, &t.path().join("b.zip"), &into).unwrap_err();
        let ok = zip_of(t.path(), "c.zip", "vodka.exe");
        for bad in ["", "..", "a\\b", "x.", "c:x"] {
            assert!(unpack(&ok, &into, bad, |_, _, _| ()).is_err(), "{bad}");
        }
        assert!(!into.exists());
        // A damaged file inside: what was unpacked goes away again.
        let mut b = fs::read(&ok).unwrap();
        let at = b.windows(9).position(|w| w == b"vodka.exe").unwrap() + 9;
        b[at] ^= 0xff;
        fs::write(&ok, b).unwrap();
        assert!(unpack(&ok, &into, "c", |_, _, _| ()).is_err());
        assert!(!into.join("c").exists());
    }
}
