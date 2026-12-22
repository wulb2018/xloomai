use super::*;
use std::io::PipeWriter;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;

/// 旁边留一个等着的：管道另一头关上时，把整组程序都结束。
/// 用它的程序崩溃时，系统也会关上那一头。
const RUN: &str = "\
exec 3<&0
( read x <&3; kill -KILL 0 ) >/dev/null 2>&1 &
x=$X_COMMAND; unset X_COMMAND
exec sh -c \"$x\" 3<&- </dev/null";

pub fn shell(command: &str) -> Command {
    let mut c = Command::new("/bin/sh");
    c.args(["-c", RUN]).env(COMMAND, command).process_group(0);
    c
}

pub fn plain(folder: &Path) -> PathBuf {
    folder.into()
}

pub fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// 命令和它启动的所有程序。自己另开会话的（`setsid`）不在里面。
pub struct Group(Mutex<Option<PipeWriter>>);

pub fn spawn(mut command: Command) -> std::io::Result<(Child, Group)> {
    let (read, write) = std::io::pipe()?;
    let child = command.stdin(Stdio::from(read)).spawn()?;
    Ok((child, Group(Mutex::new(Some(write)))))
}

impl Group {
    pub fn kill(&self, _limit: Duration) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}
