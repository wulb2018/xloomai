//! 独立的后端开发入口，供前端接入前使用。
use anyhow::{bail, ensure, Context, Result};
use std::{env, fs, path::PathBuf};

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let legacy = args.first().is_some_and(|p| p.as_os_str() == "--abi-v4");
    let (input, output, doc) = match &args[usize::from(legacy)..] {
        [input, output] => (input, output, None),
        [input, output, doc] => (input, output, Some(doc)),
        _ => bail!("用法 xir-build [--abi-v4] <输入.xir> <输出.obj|输出.xs> [工具说明.tools.json]"),
    };
    ensure!(
        doc.is_none()
            || (!legacy
                && output
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("xs"))),
        "工具说明只用于 v6 的 .xs 镜像"
    );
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
                let doc = doc
                    .map(|p| fs::read(p).with_context(|| p.display().to_string()))
                    .transpose()?;
                x_codegen::build_with_tools(&unit, output, doc.as_deref())?
            }
        }
        _ => bail!("输出文件必须以 .obj 或 .xs 结尾"),
    }
    Ok(())
}
