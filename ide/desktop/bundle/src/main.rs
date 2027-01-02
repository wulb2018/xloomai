//! Bare template: build an offline console application with the trusted X planner.
//! Sealed executable: run just its entry. No compiler, shell, or planner is needed.
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::ExitCode,
    time::Duration,
};
use x_agent::{Response, Tools};
use x_runtime::Runtime;

const TEMPLATE: &str = if cfg!(windows) {
    "x-launch.exe"
} else {
    "x-launch"
};
const WAIT: Duration = Duration::from_secs(30);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn invoke(path: &Path, name: &str, args: Value) -> Result<Value> {
    let rt = Runtime::new()?;
    let id = rt.weave(path)?;
    let call = || -> Result<Value> {
        if !rt.run_until(WAIT, |r| !r.has_pending()) {
            return Err(x_ide_text::t!("应用未在时限内激活。").into());
        }
        let tools = Tools::bind(&rt, id)?;
        if name == "main" && x_bundle::checking_boot() {
            let info = rt.image_info(id).ok_or(x_ide_text::t!("缺少入口说明。"))?;
            if info.tools.get("main").map(String::as_str) != Some("(args: List[String]) -> String")
                || info.previews.contains("main")
                || !rt.missing(id).is_empty()
            {
                return Err(x_ide_text::t!("应用入口签名不符或缺少依赖。").into());
            }
            return Ok(Value::Null);
        }
        let Response::Value(result) =
            tools.call_within(name, &args.to_string(), None, Some(WAIT))?
        else {
            return Err(x_ide_text::t!("独立入口不能提交预览。").into());
        };
        Ok(result)
    };
    let result = call();
    rt.unweave(id);
    result
}

fn source(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta =
        fs::symlink_metadata(path).map_err(|e| x_ide_text::t!("缺少构建输入 {1}：{2}", path.display(), e))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return Err(x_ide_text::t!("构建输入无效或过大：{1}", path.display()).into());
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(x_ide_text::t!("读取时构建输入长度改变。").into());
    }
    Ok(bytes)
}

fn build(template: &Path, image: &Path, output: &Path) -> Result<()> {
    if image.extension().is_none_or(|ext| ext != "xs") {
        return Err(x_ide_text::t!("请指定 x build 生成的 .xs 镜像。").into());
    }
    let plan = template.with_file_name("delivery.Builder.xs");
    let data = source(image, 128 << 20)?;
    x_link::validate_image(&data).map_err(|e| x_ide_text::t!("应用镜像无效：{1}", e))?;
    let schema = String::from_utf8(source(&image.with_extension("tools.json"), 1 << 20)?)?;
    let parent = output.parent().ok_or(x_ide_text::t!("缺少成品目录。"))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let mut budget = 512 << 20;
    let boot = File::open(template)?;
    let len = boot.metadata()?.len();
    let f = staged.as_file_mut();
    let parts = [
        x_bundle::append(TEMPLATE, boot, len, f, &mut budget)?,
        x_bundle::append("app.xs", data.as_slice(), data.len() as u64, f, &mut budget)?,
        x_bundle::append(
            "app.tools.json",
            schema.as_bytes(),
            schema.len() as u64,
            f,
            &mut budget,
        )?,
    ];
    let decision = invoke(
        &plan,
        "seal",
        json!({"windows":cfg!(windows),"schema":schema,"members":parts}),
    )
    .map_err(|e| x_ide_text::t!("无法执行 X 交付计划 {1}：{2}", plan.display(), e))?;
    let tail = decision["ok"].as_str().ok_or_else(|| {
        decision["err"]
            .as_str()
            .unwrap_or(x_ide_text::t!("未收到完整清单。"))
            .to_owned()
    })?;
    f.write_all(tail.as_bytes())?;
    x_bundle::verify(f, &parts)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    f.sync_all()?;
    staged
        .persist_noclobber(output)
        .map_err(|e| x_ide_text::t!("无法发布 {1}，未覆盖已有文件：{2}", output.display(), e.error))?;
    Ok(())
}

fn run() -> Result<()> {
    let exe = env::current_exe()?;
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if !x_bundle::embedded(&exe) {
        if x_bundle::checking_boot() {
            return Err(x_ide_text::t!("未封装应用。").into());
        }
        if let [cmd, image, out] = args.as_slice() {
            if cmd == "build" && exe.file_name() == Some(TEMPLATE.as_ref()) {
                return build(&exe, Path::new(image), Path::new(out));
            }
        }
        return Err(x_ide_text::t!("缺少应用清单。用法：x-launch build <应用.xs> <新成品路径>").into());
    }
    let input = args
        .into_iter()
        .map(|arg| arg.into_string().map_err(|_| x_ide_text::t!("参数须为 Unicode 文本。")))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let dir = x_bundle::payload(
        &exe,
        &env::temp_dir(),
        TEMPLATE,
        &["app.xs", "app.tools.json"],
    )?;
    let reply = invoke(&dir.path().join("app.xs"), "main", json!({"args":input}))?;
    if x_bundle::checking_boot() {
        return Ok(());
    }
    writeln!(
        std::io::stdout().lock(),
        "{}",
        reply.as_str().ok_or(x_ide_text::t!("应用入口必须返回 String。"))?
    )?;
    Ok(())
}

fn main() -> ExitCode {
    x_ide_text::set(x_ide_text::system());
    match run() {
        Ok(()) if x_bundle::checking_boot() => ExitCode::from(x_bundle::READY),
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("X：{e}");
            ExitCode::FAILURE
        }
    }
}
