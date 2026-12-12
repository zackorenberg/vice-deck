//! Which layer processes are running (spec 7.1 rule 1).
#[cfg(windows)]
pub fn running_names() -> Vec<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut out = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(e.szExeFile.len());
                out.push(String::from_utf16_lossy(&e.szExeFile[..len]));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[cfg(not(windows))]
pub fn running_names() -> Vec<String> {
    vec![]
}

/// The running processes among `names` (bare names like `vodka`, matched to `vodka.exe`).
pub fn running_layers(names: &[String]) -> Vec<String> {
    let running = running_names();
    let mut hits: Vec<String> = names
        .iter()
        .map(|n| format!("{}.exe", n.trim_end_matches(".exe")))
        .filter(|n| running.iter().any(|r| r.eq_ignore_ascii_case(n)))
        .collect();
    hits.sort();
    hits.dedup();
    hits
}

/// Keep the PC awake while a layer runs (preload, tools).
pub struct KeepAwake;

impl KeepAwake {
    pub fn hold() -> KeepAwake {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Power::{
                ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
            };
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        KeepAwake
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}
