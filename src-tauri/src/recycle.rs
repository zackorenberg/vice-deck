//! The Windows Recycle Bin: one file at a time, and only if it really goes there.
//!
//! Windows erases a file for good where there is no Recycle Bin (a network drive, a drive it is
//! turned off for, a file too big for it). It says so just before it starts, and then the file
//! is left where it is.
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Moves `file` to the Recycle Bin and gives back where it is now.
#[cfg(windows)]
pub fn recycle(file: &Path) -> Result<PathBuf> {
    // A thread of its own: the shell wants COM set up its own way.
    std::thread::scope(|s| s.spawn(|| shell::recycle(file)).join()).unwrap_or_else(|_| bail!(tr!("recycle.failed", path = file.display())))
}

#[cfg(not(windows))]
pub fn recycle(file: &Path) -> Result<PathBuf> {
    bail!(tr!("recycle.no_bin", path = file.display()))
}

#[cfg(windows)]
mod shell {
    use super::*;
    use anyhow::Context;
    use std::sync::{Arc, Mutex};
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows::Win32::UI::Shell::*;
    use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result as Win, implement};

    #[derive(Default)]
    struct Seen {
        no_bin: bool,
        now: Option<PathBuf>,
    }

    #[implement(IFileOperationProgressSink)]
    struct Watch(Arc<Mutex<Seen>>);

    #[allow(non_snake_case)]
    impl IFileOperationProgressSink_Impl for Watch_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> Win<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.0.lock().unwrap().no_bin = true;
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(&self, _: u32, _: Ref<'_, IShellItem>, done: HRESULT, now: Ref<'_, IShellItem>) -> Win<()> {
            if let (true, Some(i)) = (done.is_ok(), now.as_ref()) {
                self.0.lock().unwrap().now = Some(path_of(i).unwrap_or_default());
            }
            Ok(())
        }
        fn StartOperations(&self) -> Win<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Win<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Win<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<'_, IShellItem>) -> Win<()> {
            Ok(())
        }
        fn PreMoveItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Win<()> {
            Ok(())
        }
        fn PostMoveItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<'_, IShellItem>) -> Win<()> {
            Ok(())
        }
        fn PreCopyItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Win<()> {
            Ok(())
        }
        fn PostCopyItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<'_, IShellItem>) -> Win<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Win<()> {
            Ok(())
        }
        fn PostNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<'_, IShellItem>) -> Win<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> Win<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Win<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Win<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Win<()> {
            Ok(())
        }
    }

    fn path_of(i: &IShellItem) -> Option<PathBuf> {
        unsafe {
            let p = i.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        }
    }

    pub fn recycle(file: &Path) -> Result<PathBuf> {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let r = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let r = ask(file, &seen);
            CoUninitialize();
            r
        };
        let s = std::mem::take(&mut *seen.lock().unwrap());
        if s.no_bin {
            bail!(tr!("recycle.no_bin", path = file.display()));
        }
        // An error can come after the file has gone: where it is counts.
        match s.now {
            Some(p) if !file.exists() => Ok(p),
            _ => {
                r.with_context(|| tr!("recycle.failed", path = file.display()))?;
                bail!(tr!("recycle.failed", path = file.display()))
            }
        }
    }

    unsafe fn ask(file: &Path, seen: &Arc<Mutex<Seen>>) -> Win<()> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            op.SetOperationFlags(FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None)?;
            let watch: IFileOperationProgressSink = Watch(seen.clone()).into();
            op.DeleteItem(&item, &watch)?;
            op.PerformOperations()
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    /// Takes a test's own file out of the Recycle Bin again: `$R…`, and `$I…` that describes it.
    fn clean(p: &Path) {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("$R"), "{name}");
        fs::remove_file(p).unwrap();
        let _ = fs::remove_file(p.with_file_name(name.replacen("$R", "$I", 1)));
    }

    #[test]
    fn a_file_goes_to_the_recycle_bin_whole() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("vice deck test.dll");
        fs::write(&f, "whole").unwrap();
        let now = recycle(&f).unwrap();
        assert!(!f.exists());
        assert_eq!(fs::read_to_string(&now).unwrap(), "whole");
        clean(&now);
        assert!(recycle(&f).is_err(), "nothing there");
    }

    #[test]
    fn a_file_in_use_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("open.dll");
        fs::write(&f, "open").unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&f).unwrap();
        assert!(recycle(&f).is_err());
        drop(held);
        assert_eq!(fs::read_to_string(&f).unwrap(), "open");
    }
}
