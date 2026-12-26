//! Run a trusted orbit.Orbit image with an explicit, single-window grant.
mod runner;
use std::path::PathBuf;
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("expected path to orbit.Orbit.xs")?);
    let steps: u32 = args
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|v| (1..=3600).contains(v))
        .ok_or("expected steps 1..3600")?;
    let mut allow_software = false;
    let mut offscreen = false;
    for arg in args {
        match arg.as_str() {
            "--allow-software" => allow_software = true,
            "--offscreen" => offscreen = true,
            _ => return Err("unknown argument".into()),
        }
    }
    runner::launch(
        runner::Invocation {
            validate_result: |s| s.is_some_and(|s| s.starts_with("已呈现") || s == "已关闭"),
            validate_pixels: |bytes, changed| bytes == 960 * 600 * 4 && changed > 0,
            image: path,
            strand: "orbit.Orbit".into(),
            key: "gpu".into(),
            tool: "run".into(),
            input: format!(r#"{{"steps":{steps}}}"#),
            providers: Vec::new(),
        },
        offscreen,
        allow_software,
    )
}
