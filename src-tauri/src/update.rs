//! Update from a release zip you downloaded: no network. The zip is checked first (its
//! `vice-deck.exe` against the SHA-256 in its own `VERSION.txt`), then its program files replace
//! the ones beside the running exe. Everything replaced goes to `_to_delete\update-<time>\`;
//! players, saves, profiles and settings are not in a release zip and are never touched.
use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const EXE: &str = "vice-deck.exe";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub zip: String,
    pub version: String,
    pub current: String,
    /// Newer than the running version.
    pub newer: bool,
    pub exe_sha256: String,
    /// The exe's SHA-256 matches the one in the zip's VERSION.txt.
    pub verified: bool,
    /// The files it puts in place, relative to the exe's folder.
    pub files: Vec<String>,
}

/// A path inside the zip relative to its top folder; None for a folder, anything outside the
/// release's own files, or a path that climbs out.
fn rel(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 || parts.iter().any(|p| *p == ".." || p.contains(':')) {
        return None;
    }
    let inner = &parts[1..];
    let top = inner[0].to_ascii_lowercase();
    let ok = match inner.len() {
        1 => matches!(
            top.as_str(),
            "vice-deck.exe" | "readme.md" | "changelog.md" | "version.txt" | "portable.flag"
        ),
        _ => top == "docs" || top == "scripts",
    };
    ok.then(|| inner.join("\\"))
}

fn version_of(text: &str) -> Option<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .next()?
        .strip_prefix("Vice Deck ")
        .map(|v| v.trim().to_string())
}

fn sha_in(text: &str) -> Option<String> {
    let mut lines = text
        .lines()
        .skip_while(|l| !l.starts_with("SHA-256 of vice-deck.exe"));
    lines.next()?;
    lines.next().map(|l| l.trim().to_lowercase())
}

/// `1.0.0-rc.1` < `1.0.0`; numbers compare as numbers.
pub fn newer(a: &str, b: &str) -> bool {
    fn key(v: &str) -> (Vec<u64>, Option<Vec<String>>) {
        let (main, pre) = match v.split_once('-') {
            Some((m, p)) => (m, Some(p.split('.').map(String::from).collect())),
            None => (v, None),
        };
        (
            main.split('.').map(|n| n.parse().unwrap_or(0)).collect(),
            pre,
        )
    }
    let (am, ap) = key(a);
    let (bm, bp) = key(b);
    if am != bm {
        return am > bm;
    }
    match (ap, bp) {
        (None, Some(_)) => true,
        (Some(_), None) | (None, None) => false,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(&y) {
                if p != q {
                    return match (p.parse::<u64>(), q.parse::<u64>()) {
                        (Ok(m), Ok(n)) => m > n,
                        _ => p > q,
                    };
                }
            }
            x.len() > y.len()
        }
    }
}

/// Reads the zip without unpacking it.
pub fn inspect(zip_path: &Path, current: &str) -> Result<Info> {
    let mut z = zip::ZipArchive::new(
        fs::File::open(zip_path).with_context(|| tr!("io.opening", path = zip_path.display()))?,
    )
    .with_context(|| tr!("update.not_a_zip", path = zip_path.display()))?;
    let (mut files, mut version_txt, mut sha) = (vec![], None, None);
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let Some(r) = rel(f.name()) else { continue };
        if r.eq_ignore_ascii_case("VERSION.txt") {
            let mut s = String::new();
            f.read_to_string(&mut s)?;
            version_txt = Some(s);
        } else if r.eq_ignore_ascii_case(EXE) {
            let mut h = Sha256::new();
            std::io::copy(&mut f, &mut h)?;
            sha = Some(format!("{:x}", h.finalize()));
        }
        files.push(r);
    }
    let (Some(text), Some(sha)) = (version_txt, sha) else {
        bail!(tr!("update.not_a_release", path = zip_path.display()));
    };
    let version = version_of(&text)
        .ok_or_else(|| anyhow::anyhow!(tr!("update.no_version", path = zip_path.display())))?;
    files.sort();
    Ok(Info {
        zip: zip_path.display().to_string(),
        newer: newer(&version, current),
        verified: sha_in(&text).is_some_and(|s| s == sha),
        version,
        current: current.to_string(),
        exe_sha256: sha,
        files,
    })
}

/// Puts the zip's files in place in `exe_dir`; the ones they replace go to
/// `exe_dir\_to_delete\update-<stamp>\`. Returns the new exe. Undoes itself on failure.
pub fn apply(zip_path: &Path, exe_dir: &Path, current: &str, stamp: &str) -> Result<PathBuf> {
    let info = inspect(zip_path, current)?;
    if !info.verified {
        bail!(tr!("update.not_verified", version = info.version));
    }
    // Unpack beside the exe first, so the swap is renames on one drive.
    let staged = exe_dir.join(format!("_update-{stamp}"));
    fs::create_dir_all(&staged)?;
    let mut z = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let Some(r) = rel(f.name()) else { continue };
        let to = staged.join(&r);
        fs::create_dir_all(to.parent().unwrap())?;
        std::io::copy(&mut f, &mut fs::File::create(&to)?)?;
    }
    let old = exe_dir.join("_to_delete").join(format!("update-{stamp}"));
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let r = (|| -> Result<()> {
        for r in &info.files {
            let (src, dest) = (staged.join(r), exe_dir.join(r));
            // portable.flag is a setting, not a program file: keep the one there.
            if r.eq_ignore_ascii_case("portable.flag") && dest.exists() {
                continue;
            }
            let kept = if dest.exists() {
                let k = old.join(r);
                fs::create_dir_all(k.parent().unwrap())?;
                fs::rename(&dest, &k)
                    .with_context(|| tr!("update.moving", path = dest.display()))?;
                Some(k)
            } else {
                None
            };
            fs::create_dir_all(dest.parent().unwrap())?;
            done.push((dest.clone(), kept));
            fs::rename(&src, &dest).with_context(|| tr!("update.moving", path = src.display()))?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        for (dest, kept) in done.into_iter().rev() {
            let _ = fs::remove_file(&dest);
            if let Some(k) = kept {
                let _ = fs::rename(&k, &dest);
            }
        }
        return Err(e);
    }
    let _ = fs::remove_dir_all(&staged);
    Ok(exe_dir.join(EXE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn release(t: &Path, version: &str, exe: &[u8], sha_ok: bool) -> PathBuf {
        let sha = if sha_ok {
            format!("{:x}", Sha256::digest(exe))
        } else {
            "0".repeat(64)
        };
        let p = t.join(format!("vice-deck-{version}.zip"));
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        let top = format!("vice-deck-{version}-main-abc");
        for (name, data) in [
            (format!("{top}\\vice-deck.exe"), exe.to_vec()),
            (
                format!("{top}\\VERSION.txt"),
                format!("\u{feff}Vice Deck {version}\r\nBranch:   main\r\nSHA-256 of vice-deck.exe:\r\n{sha}\r\n").into_bytes(),
            ),
            (format!("{top}\\README.md"), b"new readme".to_vec()),
            (format!("{top}\\portable.flag"), b"x".to_vec()),
            (format!("{top}\\docs\\USER-GUIDE.md"), b"guide".to_vec()),
            (format!("{top}\\scripts\\Get-All.cmd"), b"@echo off".to_vec()),
            (format!("{top}\\..\\evil.txt"), b"no".to_vec()),
            (format!("{top}\\players\\zac\\player.json"), b"no".to_vec()),
        ] {
            z.start_file(name, o).unwrap();
            z.write_all(&data).unwrap();
        }
        z.finish().unwrap();
        p
    }

    #[test]
    fn versions_order_with_release_candidates_first() {
        assert!(newer("1.0.0-rc.1", "0.15.2"));
        assert!(newer("1.0.0", "1.0.0-rc.2"));
        assert!(newer("1.0.0-rc.10", "1.0.0-rc.2"));
        assert!(newer("0.15.10", "0.15.9"));
        assert!(!newer("0.15.2", "0.15.2"));
        assert!(!newer("1.0.0-rc.1", "1.0.0"));
    }

    #[test]
    fn a_checked_release_replaces_only_the_program_files_and_keeps_the_old_ones() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("Vice Deck");
        fs::create_dir_all(dir.join("players").join("zac")).unwrap();
        fs::write(dir.join(EXE), b"old exe").unwrap();
        fs::write(dir.join("README.md"), b"old readme").unwrap();
        fs::write(dir.join("portable.flag"), b"mine").unwrap();
        fs::write(dir.join("config.json"), b"{}").unwrap();
        fs::write(dir.join("players").join("zac").join("player.json"), b"zac").unwrap();

        let bad = release(t.path(), "1.0.0-rc.1", b"new exe", false);
        let i = inspect(&bad, "0.15.2").unwrap();
        assert!(i.newer && !i.verified);
        assert!(apply(&bad, &dir, "0.15.2", "s0").is_err());
        assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"old exe");

        let z = release(t.path(), "1.0.0-rc.1", b"new exe", true);
        let i = inspect(&z, "0.15.2").unwrap();
        assert!(i.verified && i.newer);
        assert_eq!(i.version, "1.0.0-rc.1");
        assert_eq!(
            i.files,
            [
                "README.md",
                "VERSION.txt",
                "docs\\USER-GUIDE.md",
                "portable.flag",
                "scripts\\Get-All.cmd",
                "vice-deck.exe"
            ]
        );
        assert_eq!(apply(&z, &dir, "0.15.2", "s1").unwrap(), dir.join(EXE));
        assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"new exe");
        assert_eq!(fs::read(dir.join("README.md")).unwrap(), b"new readme");
        assert_eq!(fs::read(dir.join("portable.flag")).unwrap(), b"mine");
        assert_eq!(
            fs::read(dir.join("players").join("zac").join("player.json")).unwrap(),
            b"zac"
        );
        assert_eq!(fs::read(dir.join("config.json")).unwrap(), b"{}");
        let old = dir.join("_to_delete").join("update-s1");
        assert_eq!(fs::read(old.join(EXE)).unwrap(), b"old exe");
        assert_eq!(fs::read(old.join("README.md")).unwrap(), b"old readme");
        assert!(!dir.join("_update-s1").exists() && !t.path().join("evil.txt").exists());
    }

    #[test]
    fn a_zip_that_isnt_a_release_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("x.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        z.start_file("top\\notes.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.finish().unwrap();
        assert!(inspect(&p, "0.15.2").is_err());
        fs::write(t.path().join("y.zip"), b"not a zip").unwrap();
        assert!(inspect(&t.path().join("y.zip"), "0.15.2").is_err());
    }
}

#[cfg(test)]
mod real_zip {
    /// `VD_UPDATE_ZIP=<release zip> cargo test a_real_release` checks one and applies it to a
    /// copy of its own folder.
    #[test]
    fn a_real_release() {
        let Some(z) = std::env::var_os("VD_UPDATE_ZIP") else {
            return;
        };
        let z = std::path::PathBuf::from(z);
        let i = super::inspect(&z, "0.15.2").unwrap();
        eprintln!("{i:?}");
        assert!(i.verified);
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(super::EXE), b"old").unwrap();
        super::apply(&z, t.path(), "0.15.2", "real").unwrap();
        assert!(std::fs::metadata(t.path().join(super::EXE)).unwrap().len() > 1_000_000);
    }
}
