//! 用可信的 shop.Prices、shop.Clock、shop.Till 演示跨线等待和并发报价。
use std::{env, path::PathBuf, time::Duration};
use x_runtime::Runtime;

fn main() -> Result<(), String> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("expected an image directory")?);
    let rt = Runtime::new()?;
    rt.weave(&dir.join("clock.xs"))?;
    rt.weave(&dir.join("shop.Prices.xs"))?;
    let id = rt.weave(&dir.join("till.xs"))?;
    rt.run_until(Duration::from_secs(2), |rt| !rt.has_pending());
    let item = "茶";
    let args = [item.as_ptr() as usize, item.len()]
        .into_iter()
        .flat_map(usize::to_le_bytes)
        .collect::<Vec<_>>();
    // till.xir 的参数记录是 UTF-8 地址及长度。buy 返回 I64，compare 返回标签和 I64。
    let run = || -> Result<(), String> {
        let bought = unsafe { rt.invoke_tool_v5(id, "buy", args.clone(), 8) }?;
        println!(
            "settled {}",
            i64::from_le_bytes(bought.bytes().try_into().unwrap())
        );
        let pair = unsafe { rt.invoke_tool_v5(id, "compare", args, 16) }?;
        if pair.bytes()[0] != 0 {
            return Err("the quote is over budget".into());
        }
        println!(
            "two quotes plus the amount sold: {}",
            i64::from_le_bytes(pair.bytes()[8..].try_into().unwrap())
        );
        Ok(())
    };
    let result = run();
    rt.unweave_all();
    for event in rt.take_events() {
        println!("{event:?}")
    }
    println!(
        "strand memory after removal: {} bytes",
        rt.live_region_bytes()
    );
    result
}
