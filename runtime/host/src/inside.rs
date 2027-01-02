//! 程序文件的参数只交给入口工具。宿主选项只取自已核对的清单。
use super::{parse, say, start::Woven, NAME};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::ExitCode,
};
use x_seal::{Fault, Program};

fn data_dir(name: &str) -> Result<PathBuf, String> {
    #[cfg(windows)]
    let key = "LOCALAPPDATA";
    #[cfg(not(windows))]
    let key = "HOME";
    let var = |key: &str| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    let home = || {
        var(key)
            .ok_or_else(|| format!("cannot find the data directory of this user: {key} is not set"))
    };
    #[cfg(windows)]
    let root = home()?;
    #[cfg(not(windows))]
    let root = match var("XDG_DATA_HOME") {
        Some(path) => path,
        None => home()?.join(".local/share"),
    };
    let dir = root.join(name);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create the data directory {}: {e}", dir.display()))?;
    Ok(dir)
}

fn value(flag: &str, raw: &str, exe: &Path, name: &str) -> Result<OsString, String> {
    let (prefix, path) = match flag {
        "--state" => ("", raw),
        "--allow-read" | "--allow-write" | "--allow-program" => match raw.split_once('=') {
            Some((_, path)) => (&raw[..raw.len() - path.len()], path),
            None => return Ok(raw.into()),
        },
        _ => return Ok(raw.into()),
    };
    // 只替换开头的一个完整记号。用系统字符串拼接，不能让随后的分隔符盖掉目录。
    let rest = |token: &str| {
        path.strip_prefix(token)
            .filter(|s| s.is_empty() || s.starts_with(['/', '\\']))
    };
    let mut out = OsString::from(prefix);
    if let Some(s) = rest("{exe}") {
        out.push(exe.parent().ok_or("cannot find the program directory")?);
        out.push(s);
    } else if let Some(s) = rest("{data}") {
        out.push(data_dir(name)?);
        out.push(s);
    } else {
        return Ok(raw.into());
    }
    Ok(out)
}

pub(super) fn launch(program: Result<Program, Fault>) -> ExitCode {
    let exe = env::current_exe()
        .unwrap_or_else(|_| PathBuf::from(env::args_os().next().unwrap_or_default()));
    let file = if exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        exe.file_stem()
    } else {
        exe.file_name()
    };
    NAME.get_or_init(|| file.unwrap_or_default().to_string_lossy().into_owned());
    let p = match program {
        Err(reason) => {
            say(format_args!(
                "this program file is damaged ({reason}); get a new copy"
            ));
            return ExitCode::from(2);
        }
        Ok(p) => p,
    };
    let mut args = Vec::new();
    for pair in p.options.chunks_exact(2) {
        args.push(OsString::from(&pair[0]));
        match value(&pair[0], &pair[1], &exe, &p.name) {
            Ok(v) => args.push(v),
            Err(e) => {
                say(e);
                return ExitCode::FAILURE;
            }
        }
    }
    // 已核对入口下标，命令行的镜像编号从 1 起。
    let Some(slot) = p.start.0.checked_add(1) else {
        return ExitCode::from(2);
    };
    args.extend([
        "--start".into(),
        format!("{slot}.{}", p.start.1).into(),
        "--".into(),
    ]);
    let args = args.into_iter().chain(env::args_os().skip(1));
    let (config, actions) = match parse(args, p.images.len()) {
        Ok(plan) => plan,
        Err(e) => {
            say(e);
            return ExitCode::from(2);
        }
    };
    let images = p
        .images
        .into_iter()
        .map(|i| Woven::Inside {
            at: exe.join(format!("{}.xs", i.unit)),
            image: i.image,
            tools: i.tools,
        })
        .collect();
    super::launch(actions, config, images)
}
