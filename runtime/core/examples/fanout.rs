//! 用本地大小写服务调用 spec/examples/fanout.x 的 compare 工具。
use std::{env, path::PathBuf};
use x_runtime::{guard, Runtime};

fn main() -> Result<(), String> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("expected an image directory")?);
    let prompt = env::args()
        .nth(2)
        .unwrap_or_else(|| "  Straße · Hello X  ".to_string());
    let rt = Runtime::new()?;
    for name in ["Upper", "Lower", "Layers"] {
        rt.weave(&dir.join(format!("fanout.{name}.xs")))?;
    }
    let id = rt.weave(&dir.join("fanout.Panel.xs"))?;
    if !rt.run_until(std::time::Duration::from_secs(3), |rt| !rt.has_pending()) {
        return Err("timed out waiting for Panel to be woven".into());
    }
    let info = rt.image_info(id).ok_or("missing v5 metadata")?;
    if info.tools.get("compare").map(String::as_str)
        != Some("(q: String) -> Result[fanout.Pair, OverBudget | fanout.AskErr]")
    {
        return Err("wrong signature of tool compare".into());
    }
    let args = [
        (prompt.as_ptr() as usize).to_le_bytes(),
        prompt.len().to_le_bytes(),
    ]
    .concat();
    // 可信 Panel 的 Result 使用 8 字节标签及填充，随后是两个 16 字节 String。prompt 活到结果释放。
    let output = unsafe { rt.invoke_tool_v5(id, "compare", args, 40) }?;
    let word = |i: usize| usize::from_le_bytes(output.bytes()[i..i + 8].try_into().unwrap());
    if output.bytes()[0] != 0 {
        return Err("compare returned an error".into());
    }
    for i in [8, 24] {
        let bytes =
            guard::copy_in(word(i), word(i + 8)).ok_or("invalid address of the result string")?;
        println!("{}", String::from_utf8(bytes).map_err(|e| e.to_string())?);
    }
    drop(output);
    rt.unweave_all();
    for e in rt.take_events() {
        if let x_runtime::Event::Log { msg, .. } = e {
            println!("{msg}")
        }
    }
    println!(
        "strand memory after removal: {} bytes",
        rt.live_region_bytes()
    );
    Ok(())
}
