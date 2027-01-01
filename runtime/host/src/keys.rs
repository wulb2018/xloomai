//! `xhost key`：存、列出、删除由宿主保管的 key。内容只从键盘或管道读，不从命令行读，也不显示。
use std::io::{self, BufRead, IsTerminal, Write};
use x_keys::{Keys, Secret};

pub const USAGE: &str =
    "usage: xhost key set <name> --to <address>   store a key that is only sent to this address (host or host:port)
       xhost key list                        list names and addresses, without the keys
       xhost key remove <name>               delete a key
  --group <name>           use another group of keys, xloom by default; for tests that must not touch everyday keys
set reads the key from the keyboard without showing it. When standard input is a pipe, it reads the first line.";

enum Command {
    Set(String, String),
    List,
    Remove(String),
}

fn parse(args: impl Iterator<Item = String>) -> Option<(Command, String)> {
    let mut words = vec![];
    let (mut to, mut group) = (None, None);
    let mut args = args;
    while let Some(arg) = args.next() {
        let option = match arg.as_str() {
            "--to" => &mut to,
            "--group" => &mut group,
            _ if arg.starts_with('-') => return None,
            _ => {
                words.push(arg);
                continue;
            }
        };
        if option.replace(args.next()?).is_some() {
            return None;
        }
    }
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let command = match (words[..].first(), &words[1.min(words.len())..], to) {
        (Some(&"set"), [name], Some(to)) => Command::Set(name.to_string(), to),
        (Some(&"list"), [], None) => Command::List,
        (Some(&"remove"), [name], None) => Command::Remove(name.to_string()),
        _ => return None,
    };
    Some((command, group.unwrap_or_else(|| x_keys::DEFAULT.into())))
}

/// 返回 None 表示用法不对。
pub fn run(args: impl Iterator<Item = String>) -> Option<Result<(), String>> {
    let (command, group) = parse(args)?;
    Some(Keys::open(&group).and_then(|keys| execute(&keys, command)))
}

fn execute(keys: &Keys, command: Command) -> Result<(), String> {
    match command {
        Command::Set(name, to) => {
            x_keys::check(&name, &to)?;
            let known = keys.set(&name, &to, &read(&name)?)?;
            println!("{} {name}", if known { "updated" } else { "saved" });
        }
        Command::List => {
            for e in keys.list()? {
                println!("{}\t{}", e.name, e.to);
            }
        }
        Command::Remove(name) => {
            if !keys.remove(&name)? {
                return Err(format!("there is no key named {name}"));
            }
            println!("removed {name}");
        }
    }
    Ok(())
}

fn read(name: &str) -> Result<Secret, String> {
    let stdin = io::stdin();
    let failed = |e: io::Error| format!("cannot read the key: {e}");
    let quiet = if stdin.is_terminal() {
        eprint!("key for {name} (not shown): ");
        io::stderr().flush().map_err(failed)?;
        Some(echo::Off::new().map_err(failed)?)
    } else {
        None
    };
    let mut line = String::new();
    let result = stdin.lock().read_line(&mut line);
    if quiet.is_some() {
        eprintln!();
    }
    drop(quiet);
    let end = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(end);
    let secret = Secret::new(line);
    result.map_err(failed)?;
    Ok(secret)
}

/// 输入时不回显，丢弃时恢复。
#[cfg(windows)]
mod echo {
    use std::io;
    const STDIN: u32 = -10i32 as u32;
    const ECHO: u32 = 4;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(kind: u32) -> isize;
        fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: isize, mode: u32) -> i32;
    }
    pub struct Off(isize, u32);
    impl Off {
        pub fn new() -> io::Result<Self> {
            let mut mode = 0;
            // SAFETY: 标准输入的句柄由系统持有，mode 在调用期间有效。
            unsafe {
                let handle = GetStdHandle(STDIN);
                if GetConsoleMode(handle, &mut mode) == 0
                    || SetConsoleMode(handle, mode & !ECHO) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(handle, mode))
            }
        }
    }
    impl Drop for Off {
        fn drop(&mut self) {
            // SAFETY: 恢复 new 里读到的状态。
            unsafe { SetConsoleMode(self.0, self.1) };
        }
    }
}

#[cfg(not(windows))]
mod echo {
    use std::{io, mem::MaybeUninit};
    pub struct Off(libc::termios);
    impl Off {
        pub fn new() -> io::Result<Self> {
            let mut state = MaybeUninit::uninit();
            // SAFETY: 成功时 tcgetattr 写满 state。
            let old = unsafe {
                if libc::tcgetattr(0, state.as_mut_ptr()) != 0 {
                    return Err(io::Error::last_os_error());
                }
                state.assume_init()
            };
            let mut quiet = old;
            quiet.c_lflag &= !libc::ECHO;
            // SAFETY: quiet 是完整的终端状态。
            if unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &quiet) } != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(old))
        }
    }
    impl Drop for Off {
        fn drop(&mut self) {
            // SAFETY: 恢复 new 里读到的状态。
            unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &self.0) };
        }
    }
}
