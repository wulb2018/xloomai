//! 给开发时验证程序文件用。镜像名按 x build 的输出取。
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use x_seal::{Image, Program};

const USAGE: &str = "usage: seal <xhost> <output> <name> <N.tool> <image.xs>... [-- option ...]";

fn make() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let host = PathBuf::from(args.next().ok_or(USAGE)?);
    let out = PathBuf::from(args.next().ok_or(USAGE)?);
    let text = |arg: OsString| {
        arg.into_string()
            .map_err(|_| "the argument is not valid Unicode")
    };
    let name = text(args.next().ok_or(USAGE)?)?;
    let start = text(args.next().ok_or(USAGE)?)?;
    let (n, tool) = start
        .split_once('.')
        .filter(|(_, t)| !t.is_empty())
        .ok_or(USAGE)?;
    let slot = n
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .ok_or(USAGE)?;
    let mut images = vec![];
    for file in args.by_ref().take_while(|s| s != "--") {
        let file = Path::new(&file);
        let unit = file
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or(USAGE)?
            .into();
        let image = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let path = file.with_extension("tools.json");
        let tools = match fs::read(&path) {
            Ok(data) => Some(data),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        images.push(Image { unit, image, tools });
    }
    let options = args.map(text).collect::<Result<_, _>>()?;
    let program = Program {
        name,
        x: env!("CARGO_PKG_VERSION").into(),
        options,
        start: (slot, tool.into()),
        images,
    };
    let size = x_seal::write(&host, &program, &out)?;
    println!("{} ({size} bytes)", out.display());
    Ok(())
}

fn main() -> ExitCode {
    match make() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("seal: {e}");
            ExitCode::FAILURE
        }
    }
}
