use std::{env, path::PathBuf, process::ExitCode};
use x_pack::{resolve, Options};

const USAGE: &str = "用法：x-pack [--locked] [--offline] [--update] [包目录或 x.pack]
默认解析当前包，将依赖锁定到 x.lock。--locked 禁止改锁，--offline 不访问 Git 源。
--update 重新选择提交，不能和 --offline 或 --locked 同用。";

fn main() -> ExitCode {
    let mut options = Options::default();
    let mut input = None;
    for arg in env::args_os().skip(1) {
        match arg.to_str() {
            Some("--locked") => options.locked = true,
            Some("--offline") => options.offline = true,
            Some("--update") => options.update = true,
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if input.is_none() && !arg.to_string_lossy().starts_with('-') => {
                input = Some(PathBuf::from(arg))
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    match resolve(&input.unwrap_or_else(|| ".".into()), options) {
        Ok(graph) => {
            for p in graph.packages.values() {
                println!(
                    "{} @{} {} {}",
                    p.manifest.name,
                    p.manifest.version,
                    p.commit.as_deref().unwrap_or("path"),
                    p.root.display()
                );
            }
            println!(
                "{} 个依赖，锁文件 {}",
                graph.packages.len() - 1,
                graph.root.join("x.lock").display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("x-pack：{e:#}");
            ExitCode::FAILURE
        }
    }
}
