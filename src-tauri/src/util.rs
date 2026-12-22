//! Small helpers shared by every module.
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn now_stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// Write a file through a temp file and a rename; keep the previous copy as `<name>.bak` when asked.
pub fn atomic_write(path: &Path, bytes: &[u8], keep_bak: bool) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| tr!("io.creating", path = dir.display()))?;
    }
    let tmp = with_suffix(path, ".tmp");
    fs::write(&tmp, bytes).with_context(|| tr!("io.writing", path = tmp.display()))?;
    if keep_bak && path.exists() {
        let _ = fs::copy(path, with_suffix(path, ".bak"));
    }
    fs::rename(&tmp, path).with_context(|| tr!("io.replacing", path = path.display()))?;
    Ok(())
}

pub fn write_json<T: serde::Serialize>(path: &Path, value: &T, keep_bak: bool) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    atomic_write(path, text.as_bytes(), keep_bak)
}

/// Read JSON, tolerating a UTF-8 BOM (PowerShell writes one), and refuse unknown major versions.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    read_json_up_to(path, 1)
}

/// As `read_json`, for a file whose format is now at version `newest`: older ones are read too.
pub fn read_json_up_to<T: serde::de::DeserializeOwned>(path: &Path, newest: u64) -> Result<T> {
    let text = read_text(path)?;
    let value: serde_json::Value =
        serde_json::from_str(&text).with_context(|| tr!("io.parsing", path = path.display()))?;
    if let Some(v) = value.get("version").and_then(|v| v.as_u64()) {
        if v == 0 || v > newest {
            bail!(tr!(
                "util.has_version_this_launcher_reads_version",
                a0 = path.display(),
                v = v,
                newest = newest
            ));
        }
    }
    serde_json::from_value(value).with_context(|| tr!("io.reading", path = path.display()))
}

pub fn read_text(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| tr!("io.reading", path = path.display()))?;
    let bytes = bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
        .unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).with_context(|| tr!("io.opening", path = path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Lower-case slug of a name: letters and digits, runs of anything else become one `-`.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "player".into() } else { out }
}

/// Copy a folder tree (following a junction at the top, since read_dir does).
pub fn copy_tree(from: &Path, to: &Path) -> Result<u64> {
    fs::create_dir_all(to)?;
    let mut n = 0;
    for e in fs::read_dir(from).with_context(|| tr!("io.reading", path = from.display()))? {
        let e = e?;
        let src = e.path();
        let dst = to.join(e.file_name());
        if e.file_type()?.is_dir() || src.is_dir() {
            n += copy_tree(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).with_context(|| tr!("io.copying", path = src.display()))?;
            n += 1;
        }
    }
    Ok(n)
}

/// Move a file or folder, also to another drive (where Windows can't rename): there it is
/// copied, the copy checked, and only then the original taken away. A failure of any other kind,
/// such as a file in use, moves nothing.
pub fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => move_by_copy(from, to),
        r => r,
    }
}

fn move_by_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    /// Copies `from` to `to` and gives back (files, bytes) read again from the copy.
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        if !from.is_dir() {
            let n = fs::copy(from, to)?;
            if fs::metadata(to)?.len() != n || fs::metadata(from)?.len() != n {
                return Err(std::io::Error::other(format!("{}: copy differs", from.display())));
            }
            return Ok(());
        }
        fs::create_dir_all(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    }
    if let Err(e) = copy(from, to) {
        // The original is whole: take the unfinished copy away again.
        let _ = if to.is_dir() { fs::remove_dir_all(to) } else { fs::remove_file(to) };
        return Err(e);
    }
    if fs::symlink_metadata(from)?.file_type().is_symlink() {
        // A link (junction): only the link goes, never what it points at.
        fs::remove_dir(from).or_else(|_| fs::remove_file(from))
    } else if from.is_dir() {
        fs::remove_dir_all(from)
    } else {
        fs::remove_file(from)
    }
}

/// Never delete: move into `<root>\_to_delete\<name>-<time>`.
pub fn move_to_delete(root: &Path, path: &Path) -> Result<PathBuf> {
    let bin = root.join("_to_delete");
    fs::create_dir_all(&bin)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".into());
    let stamp = now_stamp();
    let mut dest = bin.join(format!("{name}-{stamp}"));
    let mut n = 2;
    while dest.exists() {
        dest = bin.join(format!("{name}-{stamp}-{n}"));
        n += 1;
    }
    move_path(path, &dest)
        .with_context(|| tr!("util.moving_to", a0 = path.display(), a1 = dest.display()))?;
    Ok(dest)
}

/// Does any ancestor of `path` (or the folder itself) hold a `.larp-root` marker?
pub fn under_larp_root(path: &Path) -> Option<PathBuf> {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.join(".larp-root").exists() {
            return Some(p.to_path_buf());
        }
        cur = p.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_copies_checks_and_then_removes() {
        let t = tempfile::tempdir().unwrap();
        // The build folder is on the project's drive, which may not be the temp folder's.
        let other = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        for by_copy in [true, false] {
            let from = t.path().join("a");
            fs::create_dir_all(from.join("sub")).unwrap();
            fs::write(from.join("sub").join("x"), "text").unwrap();
            let to = other.path().join(format!("moved-{by_copy}"));
            if by_copy { move_by_copy(&from, &to) } else { move_path(&from, &to) }.unwrap();
            assert_eq!(fs::read_to_string(to.join("sub").join("x")).unwrap(), "text");
            assert!(!from.exists());
        }
        let f = t.path().join("f");
        fs::write(&f, "one").unwrap();
        let moved = move_to_delete(other.path(), &f).unwrap();
        assert!(moved.is_file() && !f.exists());
        assert!(move_path(&f, &other.path().join("g")).is_err(), "nothing there to move");
    }

    #[test]
    fn slugs() {
        assert_eq!(slugify("Zac NG+"), "zac-ng");
        assert_eq!(slugify("  ##  "), "player");
        assert_eq!(slugify("Sam's run 2"), "sam-s-run-2");
    }
}
