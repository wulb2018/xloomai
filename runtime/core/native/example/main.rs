use std::{env, path::Path, time::Duration};
use x_agent::{Response, Tools};
use x_runtime::Runtime;
mod generated {
    include!("adapter.rs");
}

fn main() -> Result<(), String> {
    let runtime = Runtime::new()?;
    let wait = Duration::from_secs(5);
    let name = "sample.Example";
    // The example links the matching synchronous reference library.
    let provider = unsafe { generated::adapter()? };
    runtime.allow_native(name, "api", provider, wait)?;
    let path = env::args().nth(1).ok_or("expected sample.Example.xs")?;
    let id = runtime.weave(Path::new(&path))?;
    if !runtime.run_until(wait, |r| !r.has_pending()) {
        return Err("activation timed out".into());
    }
    let tools = Tools::bind(&runtime, id)?;
    for (tool, args) in [
        (
            "change",
            r#"{"input":{"id":12,"inner":{"tag":1,"delta":-17,"code":0},"scale":1.25,"flags":0}}"#,
        ),
        ("sum", r#"{"input":"AQID"}"#),
        ("sum", r#"{"input":""}"#),
        ("sum", r#"{"input":"/w=="}"#),
    ] {
        match tools.call_within(tool, args, None, Some(wait))? {
            Response::Value(v) => println!("{tool} {v}"),
            Response::Draft(d) => {
                println!("{tool} {}", d.value());
                d.permit()?.commit()?;
            }
        }
    }
    runtime.disallow(name, "api", wait)?;
    println!("after revoke {:?}", runtime.resource_snapshot().native);
    Ok(())
}
