use std::{path::Path, time::Duration};
use x_agent::{Response, Tools};
use x_gpu::NativeCompute;
use x_runtime::{
    graphics::{Compute, ComputeDriver},
    Runtime,
};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("expected path to orbit.Squares.xs")?;
    let allow_software = match args.next().as_deref() {
        None => false,
        Some("--allow-software") => true,
        _ => return Err("expected --allow-software".into()),
    };
    if args.next().is_some() {
        return Err("unexpected arguments".into());
    }
    let driver = NativeCompute::open(allow_software).map_err(|e| e.to_string())?;
    println!("{} {:?}", driver.name(), driver.adapter());
    let rt = Runtime::new()?;
    let queue = Compute::new(Some(Box::new(driver))).map_err(|e| e.to_string())?;
    rt.allow_compute("orbit.Squares", "compute", queue, Duration::ZERO)?;
    let id = rt.weave(Path::new(&path))?;
    rt.run_until(Duration::from_secs(2), |r| !r.has_pending());
    let tools = Tools::bind(&rt, id)?;
    let Response::Value(value) = tools.call("verify", "{}", None)? else {
        return Err("expected direct result".into());
    };
    println!("{value}");
    if value["ok"].as_bool() != Some(true) {
        return Err("compute verification failed".into());
    }
    Ok(())
}
