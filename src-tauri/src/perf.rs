//! A run's frame rate, for the end-of-run panel: average, median and 1% low FPS from the
//! layer's "times between presents" reports, and whether the game waited on the GPU or on
//! everything before it (the CPU), from how busy the GPU's 3D engine was for the layer's process.
use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One "times between presents" report: about five seconds of frames.
#[derive(Clone, Debug, PartialEq)]
struct Window {
    /// When it ended (seconds since 1970, from the line's time stamp).
    end: f64,
    frames: f64,
    secs: f64,
    /// Frame time (ms) at cumulative share 0, 0.5, 0.95, 0.99 and 1 of the window's frames.
    q: [(f64, f64); 5],
}

impl Window {
    /// The share of this window's frames that took at most `t` ms (linear between the points).
    fn share_at(&self, t: f64) -> f64 {
        let q = &self.q;
        if t <= q[0].0 {
            return 0.0;
        }
        for w in q.windows(2) {
            let ((t0, s0), (t1, s1)) = (w[0], w[1]);
            if t <= t1 {
                return if t1 > t0 {
                    s0 + (s1 - s0) * (t - t0) / (t1 - t0)
                } else {
                    s1
                };
            }
        }
        1.0
    }
    fn median(&self) -> f64 {
        self.q[1].0
    }
}

/// What a run's frames were held back by, most of the time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Bound {
    /// The GPU was busy (90 % or more) most of the time.
    Gpu,
    /// The GPU had time to spare: the game, the layer or the CPU set the pace.
    Cpu,
    /// At the game's own frame limit most of the time.
    Capped,
    /// No side most of the time.
    Mixed,
    /// The GPU's load couldn't be read.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Perf {
    pub avg_fps: f64,
    pub median_fps: f64,
    /// 1000 / the 99th percentile frame time: 99 % of frames were at least this fast.
    pub low1_fps: f64,
    pub frames: u64,
    pub secs: f64,
    pub bound: Bound,
    /// Average 3D-engine load of the layer's process while frames were measured, %.
    pub gpu_busy: Option<f64>,
    /// Share of the measured time (%) for each of GPU-bound, CPU-bound and at the frame limit.
    pub gpu_share: f64,
    pub cpu_share: f64,
    pub capped_share: f64,
}

/// Collects the reports from the log lines.
#[derive(Clone, Debug, Default)]
pub struct Frames {
    windows: Vec<Window>,
    /// The frame interval the game asked for (its frame limit), ms, from the given time on.
    caps: Vec<(f64, f64)>,
}

fn stamp(line: &str) -> Option<f64> {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| {
        Regex::new(r"(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d(?:\.\d+)?)Z").unwrap()
    });
    let c = r.captures(line)?;
    let n = |i: usize| c[i].parse::<i64>().ok();
    let days = days_from_civil(n(1)?, n(2)?, n(3)?);
    let secs: f64 = c[6].parse().ok()?;
    Some((days * 86400 + n(4)? * 3600 + n(5)? * 60) as f64 + secs)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

impl Frames {
    pub fn ingest(&mut self, line: &str) {
        static W: OnceLock<Regex> = OnceLock::new();
        static CAP: OnceLock<Regex> = OnceLock::new();
        if line.contains("times between presents") {
            let w = W.get_or_init(|| {
                Regex::new(r"over (\d+) frames: shortest ([\d.]+) ms, median ([\d.]+), 95th percentile ([\d.]+), 99th ([\d.]+), longest ([\d.]+);.*total interval (\d+) us").unwrap()
            });
            let Some(c) = w.captures(line) else { return };
            let f = |i: usize| c[i].parse::<f64>().unwrap_or(0.0);
            let (frames, us) = (f(1), f(7));
            if frames < 2.0 || us <= 0.0 {
                return;
            }
            let mut q = [
                (f(2), 0.0),
                (f(3), 0.5),
                (f(4), 0.95),
                (f(5), 0.99),
                (f(6), 1.0),
            ];
            // Keep the points in order (rounding can tie them).
            for i in 1..5 {
                if q[i].0 < q[i - 1].0 {
                    q[i].0 = q[i - 1].0;
                }
            }
            self.windows.push(Window {
                end: stamp(line).unwrap_or(0.0),
                frames,
                secs: us / 1e6,
                q,
            });
        } else if line.contains("frame interval: asked by the title") {
            let r = CAP.get_or_init(|| Regex::new(r"interval=([\d.]+)ms").unwrap());
            if let Some(c) = r.captures(line) {
                if let Some(v) = c[1].parse().ok().filter(|v: &f64| *v > 0.0) {
                    self.caps.push((stamp(line).unwrap_or(0.0), v));
                }
            }
        }
    }

    /// The frame time (ms) below which a share `p` of all frames fell.
    fn quantile(&self, p: f64) -> f64 {
        let total: f64 = self.windows.iter().map(|w| w.frames).sum();
        let lo = self
            .windows
            .iter()
            .map(|w| w.q[0].0)
            .fold(f64::MAX, f64::min);
        let hi = self.windows.iter().map(|w| w.q[4].0).fold(0.0, f64::max);
        let (mut a, mut b) = (lo, hi);
        for _ in 0..60 {
            let m = (a + b) / 2.0;
            let s: f64 = self
                .windows
                .iter()
                .map(|w| w.frames * w.share_at(m))
                .sum::<f64>()
                / total;
            if s < p {
                a = m;
            } else {
                b = m;
            }
        }
        (a + b) / 2.0
    }

    /// The frame limit in effect at time `t`: the last one asked for by then (the first one
    /// before any).
    fn cap_at(&self, t: f64) -> Option<f64> {
        self.caps
            .iter()
            .rev()
            .find(|(at, _)| *at <= t)
            .or(self.caps.first())
            .map(|(_, v)| *v)
    }

    /// The summary, given the GPU load samples (time in seconds since 1970, load %).
    pub fn summary(&self, gpu: &[(f64, f64)]) -> Option<Perf> {
        if self.windows.is_empty() {
            return None;
        }
        let frames: f64 = self.windows.iter().map(|w| w.frames).sum();
        let secs: f64 = self.windows.iter().map(|w| w.secs).sum();
        if frames < 10.0 || secs <= 0.0 {
            return None;
        }
        let (mut g, mut c, mut k, mut known, mut load, mut loads) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for w in &self.windows {
            let capped = self
                .cap_at(w.end)
                .is_some_and(|cap| (w.median() - cap).abs() <= cap * 0.03);
            if capped {
                k += w.secs;
                known += w.secs;
                continue;
            }
            let start = w.end - w.secs;
            let inside: Vec<f64> = gpu
                .iter()
                .filter(|(t, _)| *t >= start && *t <= w.end)
                .map(|(_, v)| *v)
                .collect();
            if inside.is_empty() || w.end == 0.0 {
                continue;
            }
            let busy = inside.iter().sum::<f64>() / inside.len() as f64;
            load += busy * w.secs;
            loads += w.secs;
            known += w.secs;
            if busy >= 90.0 {
                g += w.secs;
            } else {
                c += w.secs;
            }
        }
        let pct = |x: f64| if known > 0.0 { x * 100.0 / known } else { 0.0 };
        let (gs, cs, ks) = (pct(g), pct(c), pct(k));
        let bound = if known < secs * 0.25 {
            Bound::Unknown
        } else if ks > 50.0 {
            Bound::Capped
        } else if gs > 50.0 {
            Bound::Gpu
        } else if cs > 50.0 {
            Bound::Cpu
        } else {
            Bound::Mixed
        };
        Some(Perf {
            avg_fps: frames / secs,
            median_fps: 1000.0 / self.quantile(0.5),
            low1_fps: 1000.0 / self.quantile(0.99),
            frames: frames as u64,
            secs,
            bound,
            gpu_busy: (loads > 0.0).then(|| load / loads),
            gpu_share: gs,
            cpu_share: cs,
            capped_share: ks,
        })
    }
}

/// The one-line form for the run's summary and history.
pub fn line(p: &Perf) -> String {
    let bound = match p.bound {
        Bound::Gpu => tr!("perf.bound_gpu"),
        Bound::Cpu => tr!("perf.bound_cpu"),
        Bound::Capped => tr!("perf.bound_capped"),
        Bound::Mixed => tr!("perf.bound_mixed"),
        Bound::Unknown => tr!("perf.bound_unknown"),
    };
    tr!(
        "perf.line",
        avg = format!("{:.0}", p.avg_fps),
        median = format!("{:.0}", p.median_fps),
        low = format!("{:.0}", p.low1_fps),
        bound = bound
    )
}

/// Samples how busy the GPU's 3D engine is for `pid` every two seconds until `stop`.
pub fn sample_gpu(pid: u32, stop: Arc<AtomicBool>) -> Arc<Mutex<Vec<(f64, f64)>>> {
    let out = Arc::new(Mutex::new(vec![]));
    let o = out.clone();
    std::thread::spawn(move || {
        let mut q = Query::open(pid);
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(2));
            if q.is_none() {
                q = Query::open(pid);
            }
            if let Some(v) = q.as_mut().and_then(|q| q.read()) {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                o.lock().unwrap().push((now, v));
            }
        }
    });
    out
}

#[cfg(windows)]
struct Query {
    q: windows::Win32::System::Performance::PDH_HQUERY,
    c: windows::Win32::System::Performance::PDH_HCOUNTER,
}

/// The busiest GPU engine's load, %, from `(instance name, load)` pairs of the GPU Engine
/// counter: each engine (`luid_.._phys_.._eng_..`) summed over every process, as Task Manager
/// shows it. Whatever process draws (the layer, ReShade, frame generation), it counts.
fn busiest_engine(items: &[(String, f64)]) -> Option<f64> {
    let mut engines: std::collections::HashMap<&str, f64> = std::collections::HashMap::new();
    for (name, v) in items {
        let engine = name.find("_luid_").map(|i| &name[i..]).unwrap_or(name);
        *engines.entry(engine).or_default() += v;
    }
    engines
        .into_values()
        .fold(None, |m, v| Some(m.map_or(v, |m: f64| m.max(v))))
        .map(|v| v.min(100.0))
}

#[cfg(windows)]
impl Query {
    /// Every GPU engine of every process; the instances are listed again at each read, so
    /// engines made later (the game's device) are counted too.
    fn open(_pid: u32) -> Option<Query> {
        use windows::Win32::System::Performance::*;
        use windows::core::PCWSTR;
        let path: Vec<u16> = r"\GPU Engine(*)\Utilization Percentage"
            .encode_utf16()
            .chain([0])
            .collect();
        let mut q = PDH_HQUERY::default();
        let mut c = PDH_HCOUNTER::default();
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(q, PCWSTR(path.as_ptr()), 0, &mut c) != 0 {
                PdhCloseQuery(q);
                return None;
            }
            PdhCollectQueryData(q);
        }
        Some(Query { q, c })
    }

    /// The busiest engine's load since the last read, %.
    fn read(&mut self) -> Option<f64> {
        use windows::Win32::System::Performance::*;
        unsafe {
            if PdhCollectQueryData(self.q) != 0 {
                return None;
            }
            let (mut size, mut count) = (0u32, 0u32);
            let r =
                PdhGetFormattedCounterArrayW(self.c, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            if r != PDH_MORE_DATA || size == 0 {
                return None;
            }
            // The buffer holds the items and then their names: allocate it in items' alignment.
            let n = size as usize / std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() + 1;
            let mut buf = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); n];
            if PdhGetFormattedCounterArrayW(
                self.c,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                Some(buf.as_mut_ptr()),
            ) != 0
                || count == 0
            {
                return None;
            }
            let items: Vec<(String, f64)> = buf[..count as usize]
                .iter()
                .filter(|i| i.FmtValue.CStatus == 0)
                .map(|i| {
                    (
                        i.szName.to_string().unwrap_or_default(),
                        i.FmtValue.Anonymous.doubleValue,
                    )
                })
                .collect();
            busiest_engine(&items)
        }
    }
}

#[cfg(windows)]
impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::System::Performance::PdhCloseQuery(self.q);
        }
    }
}

#[cfg(not(windows))]
struct Query;
#[cfg(not(windows))]
impl Query {
    fn open(_pid: u32) -> Option<Query> {
        None
    }
    fn read(&mut self) -> Option<f64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(at: &str, frames: u32, median: f64, p99: f64, us: u64) -> String {
        format!(
            "{at}  INFO larp_gpu::host: times between presents over {frames} frames: shortest 5.0 ms, median {median}, 95th percentile {}, 99th {p99}, longest {}; change from one to the next: median 0.5 ms, 95th percentile 2.3, largest 9.0; total interval {us} us",
            (median + p99) / 2.0,
            p99 + 10.0
        )
    }

    #[test]
    fn averages_medians_and_lows_come_from_every_window() {
        let mut f = Frames::default();
        // 10 s at ~40 fps, 10 s at ~20 fps.
        f.ingest(&win("2026-12-13T23:31:05Z", 200, 25.0, 40.0, 5_000_000));
        f.ingest(&win("2026-12-13T23:31:10Z", 200, 25.0, 40.0, 5_000_000));
        f.ingest(&win("2026-12-13T23:31:15Z", 100, 50.0, 80.0, 5_000_000));
        f.ingest(&win("2026-12-13T23:31:20Z", 100, 50.0, 80.0, 5_000_000));
        // GPU busy the first 10 s, idle-ish after.
        let t0 = stamp("2026-12-13T23:31:00Z").unwrap();
        let gpu: Vec<(f64, f64)> = (0..10)
            .map(|i| (t0 + 2.0 * i as f64 + 1.0, if i < 5 { 97.0 } else { 55.0 }))
            .collect();
        let p = f.summary(&gpu).unwrap();
        assert_eq!(p.frames, 600);
        assert!((p.avg_fps - 30.0).abs() < 0.01, "{p:?}");
        // Two thirds of the frames are the fast ones: the median frame is a fast one.
        assert!(p.median_fps > 33.0 && p.median_fps < 41.0, "{p:?}");
        // The slowest 1 % are among the slow windows' tail.
        assert!(p.low1_fps > 11.0 && p.low1_fps < 16.0, "{p:?}");
        assert_eq!(p.bound, Bound::Mixed);
        assert!((p.gpu_share - 50.0).abs() < 1.0);
        let more_cpu: Vec<(f64, f64)> = gpu.iter().map(|(t, _)| (*t, 60.0)).collect();
        assert_eq!(f.summary(&more_cpu).unwrap().bound, Bound::Cpu);
        let busy: Vec<(f64, f64)> = gpu.iter().map(|(t, _)| (*t, 99.0)).collect();
        assert_eq!(f.summary(&busy).unwrap().bound, Bound::Gpu);
        assert_eq!(f.summary(&[]).unwrap().bound, Bound::Unknown);
        assert!(line(&f.summary(&busy).unwrap()).contains("30"));
    }

    #[test]
    fn at_the_games_frame_limit_is_capped() {
        let mut f = Frames::default();
        f.ingest("2026-12-13T23:31:00Z  INFO larp_gpu::frame: frame interval: asked by the title interval=16.667ms asked_us=16667");
        for s in ["05", "10", "15"] {
            f.ingest(&win(
                &format!("2026-12-13T23:31:{s}Z"),
                300,
                16.7,
                20.0,
                5_000_000,
            ));
        }
        f.ingest(&win("2026-12-13T23:31:20Z", 150, 33.0, 50.0, 5_000_000));
        assert_eq!(f.summary(&[]).unwrap().bound, Bound::Capped);
        assert!(f.summary(&[]).unwrap().capped_share > 70.0);
    }

    #[test]
    fn the_frame_limit_in_effect_at_each_report_counts() {
        let mut f = Frames::default();
        f.ingest("2026-12-13T23:31:00Z  INFO larp_gpu::frame: frame interval: asked by the title interval=33.333ms asked_us=33333");
        for s in ["05", "10", "15"] {
            f.ingest(&win(
                &format!("2026-12-13T23:31:{s}Z"),
                150,
                33.4,
                40.0,
                5_000_000,
            ));
        }
        // The title asks for 60 at the end: the earlier reports were still at its 30 limit.
        f.ingest("2026-12-13T23:31:16Z  INFO larp_gpu::frame: frame interval: asked by the title interval=16.667ms asked_us=33333");
        f.ingest(&win("2026-12-13T23:31:21Z", 150, 33.4, 40.0, 5_000_000));
        let t0 = stamp("2026-12-13T23:31:00Z").unwrap();
        let gpu: Vec<(f64, f64)> = (0..11).map(|i| (t0 + 2.0 * i as f64 + 1.0, 50.0)).collect();
        let p = f.summary(&gpu).unwrap();
        assert!((p.capped_share - 75.0).abs() < 1.0, "{p:?}");
        assert!((p.cpu_share - 25.0).abs() < 1.0, "{p:?}");
        assert_eq!(p.bound, Bound::Capped);
    }

    #[test]
    fn the_busiest_engine_counts_every_process_on_it() {
        let e = |pid: u32, eng: u32, ty: &str, v: f64| {
            (
                format!("pid_{pid}_luid_0x0_0xD1_phys_0_eng_{eng}_engtype_{ty}"),
                v,
            )
        };
        let items = [
            e(10, 0, "3D", 60.0),
            e(20, 0, "3D", 35.0),
            e(10, 5, "Compute_0", 20.0),
            e(30, 7, "VideoDecode", 5.0),
        ];
        assert_eq!(busiest_engine(&items), Some(95.0));
        assert_eq!(busiest_engine(&[]), None);
    }

    #[test]
    fn time_stamps_are_unix_seconds() {
        assert_eq!(stamp("x 1970-01-02T00:00:01Z y"), Some(86401.0));
        assert_eq!(
            stamp("2026-12-13T23:31:27.5Z").map(|s| s as i64),
            Some(1797204687)
        );
    }

    #[test]
    fn this_pc_reads_its_own_gpu_load() {
        // The counter exists for any process; this one has no 3D engine, so it reads nothing.
        if let Some(mut q) = Query::open(std::process::id()) {
            let _ = q.read();
        }
        // VD_RUN_LOG=<a layer's log> prints its frame summary (no GPU load).
        if let Ok(path) = std::env::var("VD_RUN_LOG") {
            let mut f = Frames::default();
            for l in std::fs::read_to_string(path).unwrap().lines() {
                f.ingest(l);
            }
            eprintln!("{} windows: {:?}", f.windows.len(), f.summary(&[]));
        }
        // VD_GPU_PID=<pid of a process drawing with the GPU> prints its readings.
        if let Some(pid) = std::env::var("VD_GPU_PID")
            .ok()
            .and_then(|p| p.parse().ok())
        {
            let mut q = Query::open(pid).expect("query");
            for _ in 0..3 {
                std::thread::sleep(Duration::from_secs(1));
                eprintln!("gpu load of {pid}: {:?}", q.read());
            }
        }
    }
}
