//! Run the trusted spec/examples/notebook.x image with an explicit native provider.
use std::{path::PathBuf, time::Duration};
use x_agent::{Response, Tools};
use x_runtime::{Desktop, Runtime};
fn call(tools: &Tools<'_>, name: &str, args: &str) -> Result<bool, String> {
    let data = match tools.call_within(name, args, None, Some(Duration::from_secs(310)))? {
        Response::Value(value) => value.to_string(),
        Response::Draft(d) => {
            let data = d.value().to_string();
            d.permit()?.commit()?;
            data
        }
    };
    let v: serde_json::Value = serde_json::from_str(&data).map_err(|e| e.to_string())?;
    v["ok"].as_bool().ok_or(data)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let image = PathBuf::from(args.next().ok_or("missing notebook.Notebook.xs")?);
    let provider = std::path::absolute(args.next().ok_or("missing local desktop provider")?)?;
    let mut policy = Desktop {
        provider,
        hidden: false,
        clipboard: false,
        dialogs: true,
        tray: false,
        notification: None,
    };
    for flag in args {
        match flag.to_str() {
            Some("--clipboard") => policy.clipboard = true,
            Some("--tray") => policy.tray = true,
            Some("--hidden-check") => policy.hidden = true,
            _ => return Err("this option is not supported".into()),
        }
    }
    let hidden = policy.hidden;
    let rt = Runtime::new()?;
    let wait = Duration::from_secs(10);
    rt.allow_gui("notebook.Notebook", "desktop", policy, wait)?;
    let id = rt.weave(&image)?;
    rt.run_until(wait, |r| !r.has_pending());
    let tools = Tools::bind(&rt, id)?;
    for second in [false, true] {
        if !call(&tools, "open", &format!("{{\"second\":{second}}}"))? {
            return Err("the window was not opened".into());
        }
    }
    let mut steps = 0;
    while call(&tools, "step", "{}")? {
        steps += 1;
        if hidden && steps >= 4 {
            break;
        }
    }
    rt.disallow("notebook.Notebook", "desktop", wait)?;
    Ok(())
}
