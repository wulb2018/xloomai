//! Run the trusted spec/examples/pages image with an explicit browser provider.
use std::{path::PathBuf, time::Duration};
use x_agent::{Response, Tools};
use x_runtime::{Browser, Runtime};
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
    let image = PathBuf::from(args.next().ok_or("missing pages.Pages.xs")?);
    let provider = std::path::absolute(args.next().ok_or("missing local browser provider")?)?;
    let root = PathBuf::from(args.next().ok_or("missing directory of local page files")?);
    let mut assets = std::collections::BTreeMap::new();
    for file in ["index.html", "page.css", "page.js"] {
        assets.insert(file.to_string(), std::fs::read_to_string(root.join(file))?);
    }
    let mut policy = Browser {
        provider,
        hidden: false,
        allow_pick: false,
        entry: "index.html".into(),
        assets,
    };
    for flag in args {
        match flag.to_str() {
            Some("--hidden-check") => policy.hidden = true,
            Some("--pick") => policy.allow_pick = true,
            _ => return Err("this option is not supported".into()),
        }
    }
    let hidden = policy.hidden;
    let rt = Runtime::new()?;
    let wait = Duration::from_secs(10);
    rt.allow_browser("pages.Pages", "browser", policy, wait)?;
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
        if hidden && steps >= 120 {
            break;
        }
    }
    rt.disallow("pages.Pages", "browser", wait)?;
    Ok(())
}
