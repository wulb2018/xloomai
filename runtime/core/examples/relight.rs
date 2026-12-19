//! 在本地画布上展示一次提亮。参数为 x lower 和 xir-build 生成的可信镜像目录。
use std::{env, path::PathBuf};
use x_runtime::Runtime;

fn main() -> Result<(), String> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("需要提供镜像目录")?);
    let rt = Runtime::new()?;
    rt.weave(&dir.join("acme_canvas.MemCanvas.xs"))?;
    let id = rt.weave(&dir.join("photo_tools.relight.Relight.xs"))?;
    let info = rt.image_info(id).ok_or("缺少 v5 元数据")?;
    for (name, sig) in &info.tools {
        println!("{name}{sig}");
    }
    if info.tools.get("brighten").map(String::as_str)
        != Some("(by: U8) -> Preview[acme_canvas.Snapshot[acme_canvas.Gray8]]")
    {
        return Err("brighten 工具签名不符".into());
    }
    // 使用 spec/examples 中的可信 Relight。参数是一个 U8，Snapshot 是 8 字节的列表地址和 8 字节的版本。
    let draft = unsafe { rt.invoke_tool_v5(id, "brighten", vec![16], 16) }?;
    let rev = u64::from_le_bytes(draft.bytes()[8..16].try_into().unwrap());
    println!("画布版本 {rev}，提交提亮 16 级的草稿");
    rt.apply_v5(draft)?;
    rt.unweave_all();
    for e in rt.take_events() {
        println!("{e:?}")
    }
    println!("拆出后线内存 {} 字节", rt.live_region_bytes());
    Ok(())
}
