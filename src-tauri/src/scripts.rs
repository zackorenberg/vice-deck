//! The download scripts in the launcher's `scripts` folder. Vice Deck has no network code of its
//! own: these `.cmd` scripts (and the `get-runtimes.ps1` they call) do the downloading. Every
//! place that runs one goes through `plan` (what will run, shown to the person first) and `run`
//! (runs exactly that, in a console window of its own).
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    /// The file name, such as `Get-DLSS5.cmd`.
    pub file: String,
    /// What the script says it does (its `rem` lines, without the usage line).
    pub about: String,
    /// Its usage line, if it has one.
    pub usage: Option<String>,
    /// It takes a layer's folder as its first argument.
    pub takes_folder: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub file: String,
    /// The script's full path.
    pub script: String,
    /// The program that runs it.
    pub program: String,
    /// Its whole command line, exactly as it is run.
    pub command: String,
    /// The folder it runs in.
    pub dir: String,
}

/// The `scripts` folder shipped beside the launcher (the repository's `release-scripts` in
/// development).
pub fn dir(exe_dir: &Path) -> PathBuf {
    let shipped = exe_dir.join("scripts");
    if shipped.join("get-runtimes.ps1").is_file() {
        return shipped;
    }
    exe_dir
        .ancestors()
        .map(|a| a.join("release-scripts"))
        .find(|d| d.join("get-runtimes.ps1").is_file())
        .unwrap_or(shipped)
}

/// The `.cmd` scripts in `dir`, read fresh each time, by name.
pub fn list(dir: &Path) -> Vec<Script> {
    let mut out: Vec<Script> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().to_string();
            file.to_ascii_lowercase().ends_with(".cmd").then_some(file)
        })
        .map(|file| {
            describe(
                &file,
                &std::fs::read_to_string(dir.join(&file)).unwrap_or_default(),
            )
        })
        .collect();
    out.sort_by_key(|s| s.file.to_ascii_lowercase());
    out
}

fn describe(file: &str, text: &str) -> Script {
    let mut about = vec![];
    let mut usage = None;
    for l in text.lines().map(str::trim) {
        let Some(rem) = l
            .strip_prefix("rem ")
            .or_else(|| l.strip_prefix("REM "))
            .or_else(|| l.strip_prefix(":: "))
        else {
            if about.is_empty()
                && usage.is_none()
                && (l.is_empty() || l.eq_ignore_ascii_case("@echo off"))
            {
                continue;
            }
            break;
        };
        let rem = rem.trim();
        if let Some(u) = rem.strip_prefix("Usage:") {
            usage = Some(u.trim().replace("^|", "|"));
        } else {
            about.push(rem.to_string());
        }
    }
    let takes_folder = usage
        .as_deref()
        .is_some_and(|u| u.to_ascii_lowercase().contains("folder"));
    Script {
        file: file.to_string(),
        about: about.join(" "),
        usage,
        takes_folder,
    }
}

/// What running `file` with `args` will do. Only a script listed in `dir` can be named, and an
/// argument can't hold anything that would break out of its quotes.
pub fn plan(dir: &Path, file: &str, args: &[String]) -> Result<Plan> {
    let Some(s) = list(dir)
        .into_iter()
        .find(|s| s.file.eq_ignore_ascii_case(file))
    else {
        bail!(tr!(
            "scripts.not_in_the_scripts_folder",
            file = file,
            dir = dir.display()
        ));
    };
    for a in args {
        if a.is_empty()
            || a.chars()
                .any(|c| matches!(c, '"' | '%' | '!' | '^' | '\r' | '\n') || c.is_control())
        {
            bail!(tr!("scripts.argument_not_allowed", arg = a));
        }
    }
    let script = dir.join(&s.file);
    let program =
        std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
    let mut inner = format!("\"{}\"", script.display());
    for a in args {
        inner.push_str(&format!(" \"{a}\""));
    }
    let params = format!("/c \"{inner}\"");
    Ok(Plan {
        file: s.file,
        script: script.display().to_string(),
        command: format!("\"{program}\" {params}"),
        program,
        dir: dir.display().to_string(),
    })
}

/// The part of the command line after the program.
fn params(p: &Plan) -> &str {
    p.command[p.program.len() + 2..].trim_start()
}

/// Runs the plan in a console window of its own; returns once it is started. `ended` gets its
/// exit code when the window closes.
pub fn run(p: &Plan, ended: impl FnOnce(Option<i32>) + Send + 'static) -> Result<u32> {
    let mut c = std::process::Command::new(&p.program);
    c.current_dir(&p.dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Its own console window, so the person sees it work (tests keep it hidden).
        const FLAGS: u32 = if cfg!(test) { 0x0800_0000 } else { 0x0000_0010 };
        c.raw_arg(params(p)).creation_flags(FLAGS);
    }
    #[cfg(not(windows))]
    c.arg(params(p));
    let mut child = c.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || ended(child.wait().ok().and_then(|s| s.code())));
    Ok(pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(
            t.path().join("Get-DLSS5.cmd"),
            "@echo off\r\nrem DLSS 5 (experimental): downloads things\r\nrem into dlss5\\ beside the exe.\r\nrem Usage: Get-DLSS5.cmd [\"folder of vodka.exe\"] [RTX50 ^| RTX20-40]\r\nset \"PL_GPU=Auto\"\r\nrem not this\r\n",
        )
        .unwrap();
        std::fs::write(
            t.path().join("Check.cmd"),
            "@echo off\r\nrem Shows what's there. Downloads nothing.\r\necho hi %1\r\n",
        )
        .unwrap();
        std::fs::write(t.path().join("get-runtimes.ps1"), "").unwrap();
        std::fs::write(t.path().join("notes.txt"), "").unwrap();
        t
    }

    #[test]
    fn scripts_are_read_from_the_folder_with_what_they_say_they_do() {
        let t = folder();
        let l = list(t.path());
        assert_eq!(
            l.iter().map(|s| s.file.as_str()).collect::<Vec<_>>(),
            ["Check.cmd", "Get-DLSS5.cmd"]
        );
        assert_eq!(
            l[1].about,
            "DLSS 5 (experimental): downloads things into dlss5\\ beside the exe."
        );
        assert_eq!(
            l[1].usage.as_deref(),
            Some("Get-DLSS5.cmd [\"folder of vodka.exe\"] [RTX50 | RTX20-40]")
        );
        assert!(l[1].takes_folder && !l[0].takes_folder);
    }

    #[test]
    fn only_a_listed_script_with_plain_arguments_can_run() {
        let t = folder();
        let p = plan(
            t.path(),
            "get-dlss5.cmd",
            &[r"D:\Games\vodka 0.7".into(), "RTX50".into()],
        )
        .unwrap();
        assert_eq!(p.file, "Get-DLSS5.cmd");
        assert!(p.command.ends_with(&format!(
            "/c \"\"{}\" \"D:\\Games\\vodka 0.7\" \"RTX50\"\"",
            t.path().join("Get-DLSS5.cmd").display()
        )));
        assert!(params(&p).starts_with("/c \"\""));
        assert!(plan(t.path(), "get-runtimes.ps1", &[]).is_err());
        assert!(plan(t.path(), r"..\Get-DLSS5.cmd", &[]).is_err());
        assert!(plan(t.path(), "Nope.cmd", &[]).is_err());
        for bad in ["a\" & calc", "%PATH%", "x\ny", "a^b", ""] {
            assert!(plan(t.path(), "Check.cmd", &[bad.into()]).is_err(), "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_script_runs_with_its_arguments_and_reports_its_exit_code() {
        let t = tempfile::tempdir().unwrap();
        let out = t.path().join("out.txt");
        std::fs::write(
            t.path().join("Echo.cmd"),
            format!(
                "@echo off\r\nrem Writes its argument.\r\necho %1> \"{}\"\r\nexit /b 7\r\n",
                out.display()
            ),
        )
        .unwrap();
        let p = plan(t.path(), "Echo.cmd", &["two words & more".into()]).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        run(&p, move |c| tx.send(c).unwrap()).unwrap();
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap(),
            Some(7)
        );
        assert_eq!(
            std::fs::read_to_string(out).unwrap().trim(),
            "\"two words & more\""
        );
    }
}
