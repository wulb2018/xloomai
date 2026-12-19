//! 独立的后端开发入口，供前端接入前使用。
use anyhow::{bail, ensure, Context, Result};
use std::{env, fs, path::PathBuf};

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let legacy = args.first().is_some_and(|p| p.as_os_str() == "--abi-v4");
    let [input, output] = &args[usize::from(legacy)..] else {
        bail!("用法 xir-build [--abi-v4] <输入.xir> <输出.obj|输出.xs>")
    };
    ensure!(
        input
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("xir")),
        "输入文件必须以 .xir 结尾"
    );
    let source = fs::read_to_string(input).with_context(|| input.display().to_string())?;
    let unit = x_codegen::read_unit(&source).with_context(|| input.display().to_string())?;
    match output.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("obj") => {
            ensure!(!legacy, "--abi-v4 只用于 .xs 镜像");
            let bytes = x_codegen::object(&unit)?;
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(output, bytes).with_context(|| output.display().to_string())?;
        }
        Some(ext) if ext.eq_ignore_ascii_case("xs") => {
            if legacy {
                x_codegen::build_v4(&unit, output)?
            } else {
                x_codegen::build(&unit, output)?
            }
        }
        _ => bail!("输出文件必须以 .obj 或 .xs 结尾"),
    }
    Ok(())
}
