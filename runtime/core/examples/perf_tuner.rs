//! 使用进程内的模拟引擎字段运行 PerfTuner。第一个参数为可信镜像路径，第二个参数为当前帧率。
use std::{env, path::Path, time::Duration};
use x_runtime::{Access, Field, Plan, Runtime, State};
fn main() -> Result<(), String> {
    let path = env::args_os()
        .nth(1)
        .ok_or("expected the PerfTuner image")?;
    let fps = env::args()
        .nth(2)
        .unwrap_or_else(|| "30".into())
        .parse::<f32>()
        .map_err(|e| e.to_string())?;
    let lod = Field::new("engine.lod_bias", Access::Exclusive, 0f32.to_le_bytes());
    let mode = Field::new("engine.mode", Access::Exclusive, [0]);
    let plan = Plan::default()
        .write(lod.clone())
        .write(mode.clone())
        .input(Field::new(
            "engine.fps",
            Access::Exclusive,
            fps.to_le_bytes(),
        ))
        .input(Field::new(
            "engine.volume",
            Access::Layered,
            1f32.to_le_bytes(),
        ));
    let rt = Runtime::new()?;
    let id = rt.weave_with(Path::new(&path), &plan)?;
    rt.run_until(Duration::from_secs(3), |r| !r.has_pending());
    let state = rt.state(id);
    let show = || {
        println!(
            "mode {}, lod_bias {}",
            mode.read()[0],
            f32::from_le_bytes(lod.read().try_into().unwrap())
        )
    };
    show();
    rt.unweave_all();
    for e in rt.take_events() {
        println!("{e:?}")
    }
    show();
    println!(
        "strand memory after removal: {} bytes",
        rt.live_region_bytes()
    );
    if state != Some(State::Active) {
        return Err(format!("weaving did not finish: {state:?}"));
    }
    Ok(())
}
