//! 放进回收站。由资源管理器的接口来做，和用户自己按 Delete 一样，能从回收站还原。
use super::super::{Cause, Domain, Fault, Legacy, RawCode, Reason, Res, Source};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::{implement, w, Ref, Result, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_SHARING_VIOLATION, E_ABORT, MAX_PATH};
use windows::Win32::Storage::FileSystem::{GetVolumeNameForVolumeMountPointW, GetVolumePathNameW};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::*;

/// 会放进回收站的才有这个标记。
const RECYCLES: u32 = 0x80;
const IN_USE: [HRESULT; 3] = [
    COPYENGINE_E_SHARING_VIOLATION_SRC,
    COPYENGINE_E_SHARING_VIOLATION_DEST,
    HRESULT::from_win32(ERROR_SHARING_VIOLATION.0),
];

#[derive(Default)]
struct Outcome {
    refused: bool,
    deleted: Option<(HRESULT, bool)>,
}

#[implement(IFileOperationProgressSink)]
struct Watcher(Arc<Mutex<Outcome>>);

pub fn put(path: &str) -> Res<()> {
    let no_bin = || Fault {
        kind: Legacy::Failed(format!(
            "{path} cannot be moved to the recycle bin, so it was not deleted"
        )),
        cause: Cause {
            source: Source::Unknown,
            reason: Reason::Other,
            raw: RawCode::Unrecorded,
        },
    };
    if bin_is_off(path) {
        return Err(no_bin());
    }
    for turn in 0.. {
        let outcome = Arc::<Mutex<Outcome>>::default();
        // 这个接口要在单线程单元里用。
        let done = std::thread::scope(|threads| {
            let work = || unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
                let done = recycle(path, outcome.clone());
                CoUninitialize();
                done
            };
            threads.spawn(work).join().unwrap()
        });
        let outcome = outcome.lock().unwrap();
        if outcome.refused {
            return Err(no_bin());
        }
        let code = match (&done, outcome.deleted) {
            (Ok(()), Some((code, true))) if code.is_ok() => return Ok(()),
            (_, Some((code, _))) if code.is_err() => code,
            (Err(e), _) => e.code(),
            _ => return Err(no_bin()),
        };
        let failed = |kind: Legacy| Fault {
            cause: Cause::system(kind.reason(), Domain::HResult, code.0 as u32),
            kind,
        };
        if !IN_USE.contains(&code) {
            let why = match code {
                COPYENGINE_E_ACCESS_DENIED_SRC => return Err(failed(Legacy::Denied)),
                COPYENGINE_E_RECYCLE_PATH_TOO_LONG => "the path is too long".into(),
                COPYENGINE_E_RECYCLE_SIZE_TOO_BIG => "it is larger than the recycle bin".into(),
                code => format!("{} ({:#x})", code.message(), code.0),
            };
            return Err(failed(Legacy::Failed(format!(
                "{path} cannot be moved to the recycle bin, so it was not deleted: {why}"
            ))));
        }
        if turn == 3 {
            return Err(failed(Legacy::Busy));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    unreachable!()
}

unsafe fn recycle(path: &str, outcome: Arc<Mutex<Outcome>>) -> Result<()> {
    let act: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    let quiet = FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT;
    act.SetOperationFlags(quiet | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
    let watcher: IFileOperationProgressSink = Watcher(outcome).into();
    act.DeleteItem(&item, &watcher)?;
    act.PerformOperations()
}

/// 用户在回收站的属性里选了“不将文件移到回收站中”。这时上面的接口可能会直接删掉。
fn bin_is_off(path: &str) -> bool {
    let read = |key: PCWSTR, name: PCWSTR| {
        let (mut value, mut size) = (0u32, 4);
        let to = (&raw mut value).cast();
        let kind = RRF_RT_REG_DWORD;
        let got = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                kind,
                None,
                Some(to),
                Some(&mut size),
            )
        };
        got.is_ok() && value != 0
    };
    if read(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer"),
        w!("NoRecycleFiles"),
    ) {
        return true;
    }
    let mut disk = [0; MAX_PATH as usize + 1];
    let mut volume = [0; 64];
    let name = unsafe {
        GetVolumePathNameW(&HSTRING::from(path), &mut disk)
            .and_then(|_| GetVolumeNameForVolumeMountPointW(PCWSTR(disk.as_ptr()), &mut volume))
            .and_then(|_| Ok(PCWSTR(volume.as_ptr()).to_string()?))
    };
    // `\\?\Volume{…}\`
    let Some(id) = name
        .ok()
        .and_then(|n| Some(n[n.find('{')?..=n.find('}')?].to_owned()))
    else {
        return false;
    };
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{id}");
    read(PCWSTR(HSTRING::from(key).as_ptr()), w!("NukeOnDelete"))
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Watcher_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if flags & RECYCLES == 0 {
            self.0.lock().unwrap().refused = true;
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        code: HRESULT,
        there: Ref<IShellItem>,
    ) -> Result<()> {
        self.0.lock().unwrap().deleted = Some((code, there.is_some()));
        Ok(())
    }
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
