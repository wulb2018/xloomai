//! 设置大模型和语音识别：`xideset claude`、`xideset openai …`、`xideset voice …`。
//!
//! key 在运行以后再粘贴，不写在命令里：PowerShell 会把敲过的命令原样存进历史文件。

use std::{
    io::{self, BufRead, IsTerminal, Write},
    process::ExitCode,
};

use x_keys::{Keys, Secret};
use xide::settings::{address, group, Kind, Service, Settings};

const USAGE: &str = "\
用法：
  xideset claude                                        用 Claude 写应用
  xideset openai --url https://地址/v1 --model 模型名    用 OpenAI 兼容的大模型写应用
  xideset voice  --url https://地址/v1 --model 模型名    语音识别（OpenAI 兼容的转写接口）
  xideset show                                          看现在的设置，不显示 key

选项：
  --model 模型名     claude 默认用 claude-opus-5-6
  --url 地址         claude 默认用 https://api.anthropic.com
  --effort 程度      claude 想得多深：low、medium、high、xhigh、max，默认 medium
  --no-key           不需要 key，只能用于本机的服务
  --same-key         语音识别和大模型用同一个 key，地址也要相同

运行以后会让你粘贴 key，粘贴时不显示，按回车结束。key 存在系统的凭据管理器里。";

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut args = args.iter().map(String::as_str);
    let what = match args.next() {
        None | Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some("show") => return show(),
        Some(what @ ("claude" | "openai" | "voice")) => what,
        Some(other) => return Err(format!("不认识 `{other}`\n\n{USAGE}")),
    };
    let (mut url, mut model, mut effort) = (None, None, None);
    let (mut no_key, mut same_key) = (false, false);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} 后面少了内容"));
        match arg {
            "--url" => url = Some(value()?.trim_end_matches('/').to_string()),
            "--model" => model = Some(value()?.to_string()),
            "--effort" if what == "claude" => effort = Some(value()?.to_string()),
            "--no-key" => no_key = true,
            "--same-key" if what == "voice" => same_key = true,
            // 不把内容显示出来，它可能就是 key。
            _ => {
                return Err(format!(
                    "有不认识的选项或多余的内容。key 不要写在命令里，运行以后再粘贴\n\n{USAGE}"
                ))
            }
        }
    }
    if let Some(e) = &effort {
        if !EFFORTS.contains(&e.as_str()) {
            return Err(format!("--effort 只能是 {}", EFFORTS.join("、")));
        }
    }
    let kind = if what == "claude" { Kind::Anthropic } else { Kind::OpenAi };
    if kind == Kind::Anthropic {
        url.get_or_insert_with(|| "https://api.anthropic.com".into());
        model.get_or_insert_with(|| "claude-opus-5-6".into());
    }
    let url = url.ok_or("少了 --url，例如 --url https://api.openai.com/v1")?;
    let model = model.ok_or("少了 --model")?;
    let (to, local) = address(&url)?;
    if no_key && !local {
        return Err("--no-key 只能用于本机的服务".into());
    }

    let mut settings = Settings::load()?;
    let key = if no_key {
        None
    } else if same_key {
        let shared = settings.model.as_ref().and_then(|m| m.key.clone());
        Some(shared.ok_or("还没有设置大模型的 key，不能用 --same-key")?)
    } else {
        Some(what.to_string())
    };
    let service = Service { kind, url, model, key: key.clone(), effort };
    if same_key {
        service.secret()?;
    } else if let Some(name) = &key {
        x_keys::check(name, &to)?;
        let secret = read(name, &to)?;
        Keys::open(&group())?.set(name, &to, &secret)?;
    }
    println!("设置好了：{} {}", service.url, service.model);
    if what == "voice" {
        settings.voice = Some(service);
    } else {
        settings.model = Some(service);
    }
    settings.save()
}

fn show() -> Result<(), String> {
    let settings = Settings::load()?;
    for (what, service) in [("写应用", &settings.model), ("语音识别", &settings.voice)] {
        let Some(s) = service else {
            println!("{what}：还没有设置");
            continue;
        };
        let key = match s.secret() {
            Ok(Some(_)) => "key 已经存好".to_string(),
            Ok(None) => "不用 key".to_string(),
            Err(why) => why,
        };
        println!("{what}：{} {}，{key}", s.url, s.model);
    }
    Ok(())
}

fn read(name: &str, to: &str) -> Result<Secret, String> {
    let stdin = io::stdin();
    let failed = |e: io::Error| format!("读取 key 失败：{e}");
    let quiet = if stdin.is_terminal() {
        eprint!("粘贴 {name} 的 key 后按回车（不会显示，只会发给 {to}）：");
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
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    let secret = Secret::new(line);
    result.map_err(failed)?;
    Ok(secret)
}

/// 输入时不回显，丢弃时恢复。
#[cfg(windows)]
mod echo {
    use std::io;
    use windows_sys::Win32::System::Console::*;

    pub struct Off(CONSOLE_MODE);
    impl Off {
        pub fn new() -> io::Result<Self> {
            let mut mode = 0;
            unsafe {
                let handle = GetStdHandle(STD_INPUT_HANDLE);
                if GetConsoleMode(handle, &mut mode) == 0
                    || SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(Self(mode))
        }
    }
    impl Drop for Off {
        fn drop(&mut self) {
            unsafe { SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), self.0) };
        }
    }
}

#[cfg(not(windows))]
mod echo {
    pub struct Off;
    impl Off {
        pub fn new() -> std::io::Result<Self> {
            Err(std::io::Error::other("这个系统上请用管道传入 key"))
        }
    }
}
