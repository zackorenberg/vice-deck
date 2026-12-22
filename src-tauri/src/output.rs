//! Reading a layer's output: frame rate, shader preparation counts, shader-pack warnings and the
//! crash record the layer writes to `<data>\7952987A\crashes.log`.
use regex::Regex;
use serde::Serialize;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::OnceLock;

/// The latest frame rate the layer reported.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fps {
    pub fps: Option<f64>,
    pub frame_ms: Option<f64>,
    /// A full-window "times between presents" report was seen: the 1 s samples are then ignored.
    #[serde(skip)]
    pub has_window: bool,
}

impl Fps {
    /// Take a line; true when it changed the numbers. Lines are short, so this stays cheap.
    pub fn ingest(&mut self, line: &str) -> bool {
        static WINDOW: OnceLock<Regex> = OnceLock::new();
        static SAMPLE: OnceLock<Regex> = OnceLock::new();
        if !line.contains("fps") && !line.contains("presents") {
            return false;
        }
        let window = WINDOW.get_or_init(|| {
            Regex::new(r"times between presents over (\d+) frames:.*total interval (\d+) us")
                .unwrap()
        });
        if let Some(c) = window.captures(line) {
            let frames: f64 = c[1].parse().unwrap_or(0.0);
            let us: f64 = c[2].parse().unwrap_or(0.0);
            if frames > 0.0 && us > 0.0 {
                self.fps = Some(frames * 1e6 / us);
                self.frame_ms = Some(us / frames / 1000.0);
                self.has_window = true;
                return true;
            }
            return false;
        }
        if self.has_window {
            return false;
        }
        let sample = SAMPLE.get_or_init(|| {
            Regex::new(r"(?i)\b(\d+(?:\.\d+)?)\s*fps,?\s+(\d+(?:\.\d+)?)\s*ms/frame").unwrap()
        });
        let Some(c) = sample.captures(line) else {
            return false;
        };
        let (Ok(f), Ok(ms)) = (c[1].parse::<f64>(), c[2].parse::<f64>()) else {
            return false;
        };
        self.fps = Some(f);
        self.frame_ms = Some(ms);
        true
    }
}

/// Counts from a shader preparation run, and replacement shaders the layer did not use.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderStats {
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub cached: Option<u64>,
    pub newly_translated: Option<u64>,
    pub pipelines: Option<u64>,
    pub skipped: Option<u64>,
    /// Replacement shaders this version retired (its own translation is used instead).
    pub retired: u64,
    /// Lines saying the mode asked for isn't known to this layer.
    pub unsupported_mode: bool,
    /// NVIDIA refused Frame Warp (feature 15): it stays off for the rest of the run.
    pub frame_warp_refused: bool,
}

impl ShaderStats {
    pub fn ingest(&mut self, line: &str) {
        static PREPARED: OnceLock<Regex> = OnceLock::new();
        static PROGRESS: OnceLock<Regex> = OnceLock::new();
        let prepared = PREPARED.get_or_init(|| {
            Regex::new(r"(?i)prepared\s+(\d+)/(\d+) shaders \((\d+) cached, (\d+) newly translated, (\d+) pipelines, (\d+) skipped\)").unwrap()
        });
        let progress = PROGRESS.get_or_init(|| Regex::new(r"PROGRESS\s+(\d+)/(\d+)").unwrap());
        if line.contains("is retired; the translation is used") {
            self.retired += 1;
        } else if line.contains("CreateFeature(15) failed") {
            self.frame_warp_refused = true;
        } else if let Some(c) = prepared.captures(line) {
            let n = |i: usize| c[i].parse::<u64>().ok();
            self.done = n(1).zip(n(6)).map(|(a, b)| a + b);
            self.total = n(2);
            self.cached = n(3);
            self.newly_translated = n(4);
            self.pipelines = n(5);
            self.skipped = n(6);
        } else if line.contains("prepared") && line.contains(" 0/0 shaders") {
            // Nothing was found to prepare: a line of its own shape, and exit code 0.
            self.done = Some(0);
            self.total = Some(0);
        } else if let Some(c) = progress.captures(line) {
            self.done = c[1].parse().ok();
            self.total = c[2].parse().ok();
        } else {
            let l = line.to_ascii_lowercase();
            if (l.contains("prepare-mode") || l.contains("--pipelines"))
                && (l.contains("unexpected argument")
                    || l.contains("unrecognized")
                    || l.contains("invalid value"))
            {
                self.unsupported_mode = true;
            }
        }
    }

    /// One line for the end of a run; None when nothing was counted.
    pub fn summary(&self, interrupted: bool) -> Option<String> {
        let mut parts = vec![];
        if let (Some(d), Some(t)) = (self.done, self.total) {
            let finished = !interrupted && d >= t;
            parts.push(format!(
                "{} {d} / {t}",
                if finished {
                    tr!("output.shader_preparation_finished")
                } else {
                    tr!("output.shader_preparation_incomplete")
                }
            ));
        }
        for (label, v) in [
            ("cached", self.cached),
            (tr!("output.newly_translated"), self.newly_translated),
            ("pipelines", self.pipelines),
            ("skipped", self.skipped),
        ] {
            if let Some(v) = v {
                parts.push(format!("{v} {label}"));
            }
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// Warnings about the shader-replace folder seen in this run.
    pub fn notes(&self) -> Vec<String> {
        let mut v = vec![];
        if self.retired > 0 {
            v.push(tr!(
                "output.replacement_shader_in_the_shader_replace",
                retired = self.retired
            ));
        }
        if self.unsupported_mode {
            v.push(tr!("output.this_layer_does_not_know_the").to_string());
        }
        if self.frame_warp_refused {
            v.push(tr!("output.frame_warp_refused").to_string());
        }
        v
    }
}

/// The record `crashes.log` holds for process `pid` started at or after `started` (unix
/// seconds): its lines after the `unix time …, process …` header.
pub fn crash_record(text: &str, pid: u32, started: u64) -> Option<String> {
    text.rsplit("unix time ").find_map(|record| {
        let (header, body) = record.split_once('\n')?;
        let (time, process) = header.trim_end().split_once(", process ")?;
        (process.trim().parse::<u32>().ok()? == pid && time.trim().parse::<u64>().ok()? >= started)
            .then(|| body.trim().to_string())
    })
}

/// Read the last 64 KiB of `<data>\7952987A\crashes.log` and pick this run's record.
pub fn read_crash_record(data_dir: &Path, pid: u32, started: u64) -> Option<String> {
    let mut f = fs::File::open(data_dir.join(crate::store::TITLE_ID).join("crashes.log")).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(64 * 1024)))
        .ok()?;
    let mut bytes = vec![];
    f.read_to_end(&mut bytes).ok()?;
    crash_record(&String::from_utf8_lossy(&bytes), pid, started)
}

/// Where a crash happened: `(module, offset)` from "unhandled exception 0x… at module+0x…".
pub fn fault_site(record: &str) -> Option<(String, u64)> {
    let line = record.lines().find_map(|l| {
        let l = l.trim();
        l.strip_prefix("larp: ")
            .unwrap_or(l)
            .strip_prefix("unhandled exception ")
    })?;
    let (_, at) = line.split_once(" at ")?;
    let token = at.split_whitespace().next()?;
    let (module, offset) = token.rsplit_once("+0x")?;
    if module.is_empty() || module.len() > 120 {
        return None;
    }
    Some((module.to_string(), u64::from_str_radix(offset, 16).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_from_both_line_kinds() {
        let mut f = Fps::default();
        assert!(!f.ingest("INFO larp_gpu::pipeline::make: pipelines queued"));
        assert!(f.ingest("2026-12-12T23:10:13Z  INFO larp_gpu::host: 30.0 fps, 33.3 ms/frame (0.1 ms preparing), 23 draws/frame"));
        assert_eq!(f.fps, Some(30.0));
        assert_eq!(f.frame_ms, Some(33.3));
        assert!(f.ingest(
            "times between presents over 300 frames: p50 16 ms, total interval 5000000 us"
        ));
        assert!((f.fps.unwrap() - 60.0).abs() < 1e-9);
        // After a full-window report the 1 s samples no longer count.
        assert!(!f.ingest("25.0 fps, 40.0 ms/frame"));
        assert!((f.fps.unwrap() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn shader_counts_and_notes() {
        let mut s = ShaderStats::default();
        s.ingest("PROGRESS 10/40");
        assert_eq!((s.done, s.total), (Some(10), Some(40)));
        s.ingest(
            "prepared 38/40 shaders (30 cached, 8 newly translated, 1200 pipelines, 2 skipped)",
        );
        assert_eq!(
            (s.done, s.total, s.cached, s.skipped),
            (Some(40), Some(40), Some(30), Some(2))
        );
        assert_eq!(
            s.summary(false).unwrap(),
            "Shader preparation finished: 40 / 40 · 30 cached · 8 newly translated · 1200 pipelines · 2 skipped"
        );
        assert!(
            s.summary(true)
                .unwrap()
                .starts_with("Shader preparation incomplete")
        );
        s.ingest("INFO larp_gpu::shader_replace: shader replacement 1d7b.vertex.dxil is retired; the translation is used file=x");
        s.ingest("error: unexpected argument '--prepare-mode' found");
        assert_eq!(s.notes().len(), 2);
        s.ingest("WARN larp_gpu::framewarp: frame warp (Reflex 2): CreateFeature(15) failed result=0xbad0000b width=2112 height=1272");
        assert_eq!(s.notes().len(), 3);
        assert!(ShaderStats::default().summary(false).is_none());
    }

    #[test]
    fn crash_record_and_site() {
        let text = "unix time 100, process 7\nlarp: old crash\n\nunix time 200, process 9\nlarp: unhandled exception 0x80000003 at larp-image-b99f876b74d4a77f.dll+0x3e42541\n  #0 x\n\nunix time 300, process 11\nlarp: host GPU failure: device removed (0x887A0005)\n";
        assert!(crash_record(text, 9, 250).is_none(), "older than the run");
        let r = crash_record(text, 9, 150).unwrap();
        assert!(r.starts_with("larp: unhandled exception"));
        assert_eq!(
            fault_site(&r),
            Some(("larp-image-b99f876b74d4a77f.dll".into(), 0x3e42541))
        );
        assert!(crash_record(text, 11, 0).unwrap().contains("0x887A0005"));
        assert!(fault_site("larp: host GPU failure").is_none());
    }

    #[test]
    fn reads_crash_log_from_data_folder() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join(crate::store::TITLE_ID);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("crashes.log"), "unix time 500, process 42\nlarp: unhandled exception 0xc0000005 at nvwgf2umx.dll+0x10\n").unwrap();
        let r = read_crash_record(t.path(), 42, 400).unwrap();
        assert_eq!(fault_site(&r).unwrap().0, "nvwgf2umx.dll");
        assert!(read_crash_record(t.path(), 43, 0).is_none());
    }
}
