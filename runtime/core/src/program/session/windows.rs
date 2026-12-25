use super::*;
use std::{
    ffi::OsStr,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::CompareStringOrdinal,
    System::{Console::*, JobObjects::*, Pipes::CreatePipe, Threading::*, IO::CancelSynchronousIo},
};
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
fn compare(a: &OsStr, b: &OsStr) -> i32 {
    unsafe { CompareStringOrdinal(wide(a).as_ptr(), -1, wide(b).as_ptr(), -1, 1) }
}
pub(super) fn same(a: &OsString, b: &OsString) -> bool {
    compare(a, b) == 2
}
pub(super) fn eof(e: &io::Error, _terminal: bool) -> bool {
    e.kind() == ErrorKind::BrokenPipe
}
pub(super) fn cancel_read(thread: &thread::JoinHandle<()>) {
    unsafe {
        CancelSynchronousIo(thread.as_raw_handle());
    }
}
pub(super) fn write(f: &mut File, b: &[u8], state: &Mutex<State>) -> io::Result<usize> {
    let mut pipe = f.try_clone()?;
    let bytes = b.to_vec();
    let task = thread::Builder::new().spawn(move || pipe.write(&bytes))?;
    while !task.is_finished() {
        let stop = {
            let s = state.lock().unwrap();
            s.stop.is_some() || s.exited
        };
        if stop {
            unsafe {
                CancelSynchronousIo(task.as_raw_handle());
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    task.join().unwrap_or_else(|_| Err(closed()))
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn pipe() -> io::Result<(File, File)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    unsafe {
        check(CreatePipe(&mut r, &mut w, null(), 0))?;
        Ok((File::from_raw_handle(r), File::from_raw_handle(w)))
    }
}
fn coord((columns, rows): Size) -> COORD {
    COORD {
        X: columns as i16,
        Y: rows as i16,
    }
}
struct Terminal(HPCON);
impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe { ClosePseudoConsole(self.0) }
    }
}
struct Attributes(Vec<usize>);
impl Attributes {
    fn new(n: u32) -> io::Result<Self> {
        let mut size = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), n, 0, &mut size);
        }
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0usize; size.div_ceil(size_of::<usize>())];
        unsafe {
            check(InitializeProcThreadAttributeList(
                buf.as_mut_ptr().cast(),
                n,
                0,
                &mut size,
            ))?
        }
        Ok(Self(buf))
    }
    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.ptr()) }
    }
}
fn command(program: &Path, r: &Request) -> io::Result<Vec<u16>> {
    let mut cmd = Vec::new();
    for s in std::iter::once(program.as_os_str()).chain(r.args.iter().map(OsString::as_os_str)) {
        if !cmd.is_empty() {
            cmd.push(32)
        }
        cmd.push(34);
        let mut slashes = 0;
        for ch in s.encode_wide() {
            if ch == 92 {
                slashes += 1;
                continue;
            }
            let n = if ch == 34 { 2 * slashes + 1 } else { slashes };
            cmd.extend(std::iter::repeat_n(92, n));
            slashes = 0;
            cmd.push(ch)
        }
        cmd.extend(std::iter::repeat_n(92, 2 * slashes));
        cmd.push(34);
        if cmd.len() >= 32767 {
            return Err(bad());
        }
    }
    cmd.push(0);
    Ok(cmd)
}
pub(super) struct Process {
    handle: OwnedHandle,
    job: Option<OwnedHandle>,
    id: u32,
    terminal: Option<Terminal>,
    finished: bool,
    pub input: Option<File>,
    pub output: [Option<File>; 2],
}

fn job() -> io::Result<OwnedHandle> {
    unsafe {
        let h = CreateJobObjectW(null(), null());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(h);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        ))?;
        Ok(handle)
    }
}
impl Process {
    pub fn start(program: &Path, dir: &Path, r: &Request) -> Result<Self, Box<Detail>> {
        Self::spawn(program, dir, r)
            .map_err(|e| Box::new(Detail::before(Stage::Start, Cause::io(&e))))
    }
    fn spawn(program: &Path, dir: &Path, r: &Request) -> io::Result<Self> {
        let mut cmd = command(program, r)?;
        let mut entries = r
            .env
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| (k, v)))
            .collect::<Vec<_>>();
        entries.sort_by(|a, b| compare(a.0, b.0).cmp(&2));
        let mut env = Vec::<u16>::new();
        for (k, v) in entries {
            env.extend(k.encode_wide());
            env.push(61);
            env.extend(wide(v))
        }
        if env.is_empty() {
            env.push(0)
        }
        env.push(0);
        let job = if r.mode == 0 { None } else { Some(job()?) };
        let mut attrs = Attributes::new(1 + u32::from(job.is_some()))?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attrs.ptr();
        let (read, input) = pipe()?;
        let (out, write) = pipe()?;
        let mut error = None;
        let mut terminal = None;
        let mut handles = [read.as_raw_handle(), write.as_raw_handle(), null_mut()];
        let mut err_write = None;
        let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
        let job_handle = job.as_ref().map_or(null_mut(), AsRawHandle::as_raw_handle);
        // All attribute values and owned handles remain live through CreateProcess.
        // JOB_LIST applies before the first instruction, even for strict trees.
        unsafe {
            if job.is_some() {
                check(UpdateProcThreadAttribute(
                    attrs.ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                    (&raw const job_handle).cast(),
                    size_of::<HANDLE>(),
                    null_mut(),
                    null(),
                ))?;
            }
            // Never copy redirected host streams into a pseudoconsole child.
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            if let Some(size) = r.terminal {
                let mut h = 0;
                let code = CreatePseudoConsole(coord(size), handles[0], handles[1], 0, &mut h);
                if code < 0 {
                    return Err(io::Error::other("ConPTY unavailable"));
                }
                terminal = Some(Terminal(h));
                check(UpdateProcThreadAttribute(
                    attrs.ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    h as *const _,
                    size_of::<HPCON>(),
                    null_mut(),
                    null(),
                ))?;
            } else {
                flags |= CREATE_NO_WINDOW;
                let (err, w) = pipe()?;
                error = Some(err);
                handles[2] = w.as_raw_handle();
                err_write = Some(w);
                for h in handles {
                    check(SetHandleInformation(
                        h,
                        HANDLE_FLAG_INHERIT,
                        HANDLE_FLAG_INHERIT,
                    ))?
                }
                startup.StartupInfo.hStdInput = handles[0];
                startup.StartupInfo.hStdOutput = handles[1];
                startup.StartupInfo.hStdError = handles[2];
                check(UpdateProcThreadAttribute(
                    attrs.ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    handles.as_ptr().cast(),
                    size_of_val(&handles),
                    null_mut(),
                    null(),
                ))?;
            }
            let mut pi = PROCESS_INFORMATION::default();
            check(CreateProcessW(
                wide(program.as_os_str()).as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                i32::from(terminal.is_none()),
                flags,
                env.as_ptr().cast(),
                wide(dir.as_os_str()).as_ptr(),
                &startup.StartupInfo,
                &mut pi,
            ))?;
            drop(err_write);
            drop(OwnedHandle::from_raw_handle(pi.hThread));
            Ok(Self {
                handle: OwnedHandle::from_raw_handle(pi.hProcess),
                id: pi.dwProcessId,
                job,
                terminal,
                finished: false,
                input: Some(input),
                output: [Some(out), error],
            })
        }
    }
    pub fn pid(&self) -> u32 {
        self.id
    }
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let h = self.terminal.as_ref().ok_or_else(bad)?.0;
        if unsafe { ResizePseudoConsole(h, coord(size)) } < 0 {
            return Err(unavailable());
        }
        Ok(())
    }
    pub fn signal(&self, n: u32, group: bool) -> io::Result<()> {
        if n != 1 {
            return Err(unavailable());
        }
        unsafe {
            if group {
                let j = self.job.as_ref().ok_or_else(bad)?;
                check(TerminateJobObject(j.as_raw_handle(), 1))
            } else {
                check(TerminateProcess(self.handle.as_raw_handle(), 1))
            }
        }
    }
    pub fn poll(&mut self) -> io::Result<Option<Option<Exit>>> {
        let h = self.handle.as_raw_handle();
        unsafe {
            match WaitForSingleObject(h, 0) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    check(GetExitCodeProcess(h, &mut code))?;
                    self.finished = true;
                    Ok(Some(Some(Exit::Code(code))))
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
    pub fn kill_wait(&mut self) -> Option<Exit> {
        if self.finished {
            return None;
        }
        if self.signal(1, self.job.is_some()).is_err() {
            let _ = self.signal(1, false);
        }
        unsafe {
            WaitForSingleObject(self.handle.as_raw_handle(), INFINITE);
        }
        self.poll().ok().flatten().flatten()
    }
    pub fn finish(&mut self) {
        self.job.take();
        self.terminal.take();
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if !self.finished {
            self.kill_wait();
        }
    }
}
