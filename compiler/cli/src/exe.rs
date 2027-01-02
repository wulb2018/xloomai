//! 从带 start 的包做成一个程序文件。镜像和自动放行跟 x run 用同一份规则。
use crate::{check_and_lower, display, run, Show};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};
use x_seal::{Image, Program, OPTIONS};

const ONE: &str = "--exe takes one package directory";
const START: &str =
    "--exe needs a command-line program; add `start Strand.tool` to x.pack (spec/run.md section 3)";

fn bad(message: impl std::fmt::Display) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(2)
}

/// 普通构建继续走原来的参数解析。不要把 --out 的值认成选项。
pub(crate) fn build(args: &[String]) -> Option<ExitCode> {
    let mut flags = args.iter().peekable();
    let mut exe = false;
    let mut first = None;
    while let Some(arg) = flags.next() {
        match arg.as_str() {
            "--exe" => {
                exe = true;
                flags.next();
            }
            "--out" | "--xir" => {
                flags.next();
            }
            option if run::FOR_HOST.contains(&option) => {
                first.get_or_insert(option);
                if !flags.peek().is_some_and(|s| s.starts_with("--")) {
                    flags.next();
                }
            }
            _ => {}
        }
    }
    if !exe {
        return first.map(|s| {
            bad(format!(
                "{s} only goes with --exe; images are allowed when they are run"
            ))
        });
    }
    Some(match make(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    })
}

fn make(args: &[String]) -> Result<(), ExitCode> {
    let mut pack = x_pack::Options::default();
    let mut input = None;
    let mut out = None;
    let mut json = false;
    let mut options = vec![];
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| bad(format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--exe" if out.is_none() => out = Some(PathBuf::from(value()?)),
            "--locked" => pack.locked = true,
            "--offline" => pack.offline = true,
            "--update" => pack.update = true,
            "--json" => json = true,
            "--out" | "--xir" => {
                return Err(bad(format!("--exe and {arg} cannot be used together")))
            }
            flag if run::FOR_HOST.contains(&flag) => {
                if !OPTIONS.contains(&flag) {
                    return Err(bad(format!(
                        "{arg} cannot be used in a program file: it needs images on disk"
                    )));
                }
                let raw = if matches!(flag, "--stack" | "--memory") {
                    let raw = args.next().map_or("", String::as_str);
                    x_seal::size(flag, raw).map_err(bad)?;
                    raw.to_owned()
                } else {
                    value()?.clone()
                };
                options.extend([arg.clone(), raw]);
            }
            flag if flag.starts_with("--") => return Err(bad(crate::USAGE)),
            dir if input.is_none() && Path::new(dir).is_dir() => input = Some(dir),
            _ => return Err(bad(ONE)),
        }
    }
    let dir = input.ok_or_else(|| bad(ONE))?;
    let mut out = out.ok_or_else(|| bad(crate::USAGE))?;
    if cfg!(windows) && out.extension().is_none() {
        out.set_extension("exe");
    }
    let host = run::host().map_err(bad)?;
    let xir = x_lower::Options {
        xir: x_xir::Version::V0_2,
        ..Default::default()
    };
    let (p, lowered, errors) = check_and_lower(
        &[dir],
        "compiled",
        Some(pack),
        xir,
        if json { Show::Aside } else { Show::Text },
    )?;
    if errors > 0 {
        eprintln!(
            "lowering found {}, so no images were made",
            crate::many(errors, "error")
        );
        return Err(ExitCode::FAILURE);
    }
    let units: Vec<_> = lowered.units.iter().filter(|u| !u.library).collect();
    let entry = run::program(&p, &units).ok_or_else(|| bad(START))?;
    let name = p
        .world
        .packages
        .iter()
        .find(|p| p.is_root)
        .ok_or_else(|| bad(START))?
        .name
        .clone();
    let (number, tool) = entry.at.split_once('.').ok_or_else(|| bad(START))?;
    let index = number
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .ok_or_else(|| bad(START))?;
    let auto = entry.automatic(&options);
    let needs = run::not_allowed(&units, &options, Some(&auto));
    for at in auto {
        options.extend(["--allow-console".into(), at]);
    }
    let described = x_lower::tools::describe_built(&p);
    let images = run::Images::new().map_err(bad)?;
    let mut parts = vec![];
    for u in units {
        let path = run::image(&images.0, u, &described).map_err(|e| {
            eprintln!("{e}");
            ExitCode::FAILURE
        })?;
        let read = |path: &Path| {
            fs::read(path).map_err(|e| bad(format!("{}: cannot read: {e}", display(path))))
        };
        let doc = path.with_extension("tools.json");
        parts.push(Image {
            unit: u.name.clone(),
            image: read(&path)?,
            tools: doc.is_file().then(|| read(&doc)).transpose()?,
        });
    }
    let program = Program {
        name,
        x: env!("CARGO_PKG_VERSION").into(),
        options,
        start: (index, tool.to_owned()),
        images: parts,
    };
    drop(images);
    let file = display(&out);
    let failed = |e| bad(format!("{file}: cannot write: {e}"));
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| failed(e.to_string()))?;
    }
    let notices =
        licenses(&host.with_file_name("licenses"), &out).map_err(|e| failed(e.to_string()))?;
    let size = x_seal::write(&host, &program, &out).map_err(failed)?;
    run::show_missing(&needs);
    for pair in program.options.chunks_exact(2) {
        let path = match pair[0].as_str() {
            "--state" => pair[1].as_str(),
            "--allow-read" | "--allow-write" | "--allow-program" => match pair[1].split_once('=') {
                Some((_, path)) => path,
                None => continue,
            },
            _ => continue,
        };
        if Path::new(path).is_absolute() {
            eprintln!("{path} is a path on this computer; the program looks for the same path where it runs");
        }
    }
    let licenses = if let Some((path, data)) = notices {
        fs::write(&path, data)
            .map_err(|e| bad(format!("{}: cannot write: {e}", display(&path))))?;
        Some(display(&path))
    } else {
        None
    };
    if json {
        println!(
            "{}",
            serde_json::json!({"exe":file,"size":size,"options":program.options,"needs":needs,"licenses":licenses})
        );
    } else {
        println!("{file}");
        eprintln!(
            "made one program of {:.1} MB; it runs without X",
            size as f64 / 1_000_000.0
        );
    }
    if let Some(path) = licenses {
        eprintln!("{path} holds the notices for the libraries inside; hand it over together with the program");
    } else {
        eprintln!("there is no licenses directory next to x, so no notices were written; before you hand the program over, add them yourself (tools/release/licenses.sh)");
    }
    Ok(())
}

fn licenses(dir: &Path, out: &Path) -> io::Result<Option<(PathBuf, Vec<u8>)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut paths = vec![];
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            paths.push(entry.path());
        }
    }
    paths.sort();
    let mut text = vec![];
    for path in paths {
        text.extend_from_slice(
            format!(
                "===== {} =====\n",
                path.file_name().unwrap().to_string_lossy()
            )
            .as_bytes(),
        );
        text.extend_from_slice(&fs::read(path)?);
        if !text.ends_with(b"\n") {
            text.push(b'\n');
        }
    }
    let name = if out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        out.file_stem()
    } else {
        out.file_name()
    };
    let mut name = name.unwrap_or_default().to_owned();
    name.push("-licenses.txt");
    Ok(Some((out.with_file_name(name), text)))
}
