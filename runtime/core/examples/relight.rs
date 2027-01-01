//! 在本地画布上展示一次提亮。参数为 x lower 和 xir-build 生成的可信镜像目录。
use std::{env, path::PathBuf};
use x_runtime::Runtime;

fn main() -> Result<(), String> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("expected an image directory")?);
    let rt = Runtime::new()?;
    rt.weave(&dir.join("acme_canvas.MemCanvas.xs"))?;
    let id = rt.weave(&dir.join("photo_tools.relight.Relight.xs"))?;
    let info = rt.image_info(id).ok_or("missing v5 metadata")?;
    for (name, sig) in &info.tools {
        println!("{name}{sig}");
    }
    if info.tools.get("brighten").map(String::as_str)
        != Some("(by: U8) -> Preview[acme_canvas.Snapshot[acme_canvas.Gray8]]")
    {
        return Err("wrong signature of tool brighten".into());
    }
    // 使用 spec/examples 中的可信 Relight。参数是一个 U8，Snapshot 是 8 字节的列表地址和 8 字节的版本。
    let draft = unsafe { rt.invoke_tool_v5(id, "brighten", vec![16], 16) }?;
    let rev = u64::from_le_bytes(draft.bytes()[8..16].try_into().unwrap());
    println!("canvas version {rev}, submitting a draft that brightens by 16");
    rt.apply_v5(draft)?;
    rt.unweave_all();
    for e in rt.take_events() {
        println!("{e:?}")
    }
    println!(
        "strand memory after removal: {} bytes",
        rt.live_region_bytes()
    );
    Ok(())
}
