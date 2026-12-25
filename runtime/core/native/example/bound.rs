use std::{env, path::Path, time::Duration};
use x_agent::{Response, Tools};
use x_runtime::{
    binding::{Approval, Binding, Mode},
    Runtime,
};
mod generated {
    include!("adapter.rs");
}

fn main() -> Result<(), String> {
    // Only the sum library built by this example, in a trusted directory.
    let binding = unsafe { generated::binding() };
    Binding::dispatch_worker(&[binding]);
    let args: Vec<_> = env::args().collect();
    let [_, digest, mode, path] = args.as_slice() else {
        return Err("expected digest, mode and X image".into());
    };
    let mode = match mode.as_str() {
        "trusted" => Mode::Trusted,
        "worker" => Mode::Worker,
        _ => return Err("unsupported isolation".into()),
    };
    let wait = Duration::from_secs(5);
    let rt = Runtime::new()?;
    let adapter = binding.adapter(Approval {
        digest,
        mode,
        permissions: &["sample.sum"],
        worker_timeout: wait,
    })?;
    rt.allow_native("mathlib.Example", "api", adapter, wait)?;
    let id = rt.weave(Path::new(path))?;
    if !rt.run_until(wait, |r| !r.has_pending()) {
        return Err("activation timeout".into());
    }
    let tools = Tools::bind(&rt, id)?;
    for arg in ["AQID", "", "/w=="] {
        let json = format!(r#"{{"input":"{arg}"}}"#);
        match tools.call_within("sum", &json, None, Some(wait))? {
            Response::Value(v) => println!("{v}"),
            Response::Draft(d) => {
                println!("{}", d.value());
                d.permit()?.commit()?;
            }
        }
    }
    rt.disallow("mathlib.Example", "api", wait)?;
    println!("drained {:?}", rt.resource_snapshot().native);
    Ok(())
}
