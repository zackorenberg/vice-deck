//! Unpacking zips: the one place that writes a zip's files to disk.
use anyhow::{Context, Result};
use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

pub fn open(path: &Path) -> Result<zip::ZipArchive<fs::File>> {
    let f = fs::File::open(path).with_context(|| tr!("io.opening", path = path.display()))?;
    zip::ZipArchive::new(f).with_context(|| tr!("zips.not_a_zip", path = path.display()))
}

/// An entry's path, or None when it would land outside the folder it is unpacked into.
pub fn safe_path<R: Read>(f: &zip::read::ZipFile<'_, R>) -> Option<PathBuf> {
    let p = f.enclosed_name()?;
    // `name:stream` writes a hidden stream of another file.
    (!p.to_string_lossy().contains(':')).then_some(p)
}

/// Unpacks into `to`. `place` says where an entry goes inside it (None leaves it out);
/// `progress` gets the bytes written so far and the file being written.
pub fn unpack<R: Read + Seek>(
    z: &mut zip::ZipArchive<R>,
    to: &Path,
    place: impl Fn(&Path) -> Option<PathBuf>,
    mut progress: impl FnMut(u64, &Path),
) -> Result<()> {
    let mut written = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(rel) = safe_path(&f).and_then(|p| place(&p)) else { continue };
        let out = to.join(&rel);
        if f.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        progress(written, &rel);
        if let Some(d) = out.parent() {
            fs::create_dir_all(d)?;
        }
        let mut dest = fs::File::create(&out).with_context(|| tr!("io.writing", path = out.display()))?;
        written += std::io::copy(&mut f, &mut dest).with_context(|| tr!("io.writing", path = out.display()))?;
    }
    Ok(())
}
