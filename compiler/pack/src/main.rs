use std::{env, path::PathBuf, process::ExitCode};
use x_pack::{resolve, Options};

const USAGE: &str = "usage: x-pack [--locked] [--offline] [--update] [package directory or x.pack]
resolves the dependencies of the current package by default and locks them in x.lock.
--locked does not change the lock file; --offline does not access Git sources.
--update selects commits again and cannot be used with --offline or --locked.";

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
                "{} dependencies, lock file {}",
                graph.packages.len() - 1,
                graph.root.join("x.lock").display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("x-pack: {e:#}");
            ExitCode::FAILURE
        }
    }
}
