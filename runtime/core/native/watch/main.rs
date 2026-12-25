use std::{env, fs, path::Path, thread, time::Duration};
use x_agent::{Response, Tools};
use x_runtime::{
    binding::{Approval, Mode},
    Runtime,
};
mod generated {
    include!("adapter.rs");
}

fn once(tools: &Tools<'_>, ms: u32) -> Result<String, String> {
    let args = format!(r#"{{"timeout_ms":{ms}}}"#);
    match tools.call_within("once", &args, None, Some(Duration::from_secs(8)))? {
        Response::Draft(d) => {
            let v = d.value().to_string();
            d.permit()?.commit()?;
            Ok(v)
        }
        Response::Value(v) => Ok(v.to_string()),
    }
}
fn main() -> Result<(), String> {
    let argv: Vec<_> = env::args().collect();
    let [_, digest, image, path] = argv.as_slice() else {
        return Err("expected approval, image, directory".into());
    };
    let dir = Path::new(path);
    let wait = Duration::from_secs(5);
    let approval = || Approval {
        digest,
        mode: Mode::Trusted,
        permissions: &["directory.observe"],
        worker_timeout: wait,
    };
    // SAFETY: the fixture builds both the approved provider and adapter locally.
    let binding = unsafe { generated::binding() };
    if binding.adapter(approval()).is_ok()
        || binding
            .directory_adapter(approval(), Path::new(image))
            .is_ok()
    {
        return Err("missing directory check".into());
    }
    let rt = Runtime::new()?;
    let name = "watch.Watch";
    rt.allow_native(
        name,
        "api",
        binding.directory_adapter(approval(), dir)?,
        wait,
    )?;
    let id = rt.weave(Path::new(image))?;
    rt.run_until(wait, |r| !r.has_pending());
    let tools = Tools::bind(&rt, id)?;
    println!("zero {}", once(&tools, 0)?);
    println!("invalid {}", once(&tools, 30001)?);
    let first = dir.join("alpha");
    let second = dir.join("beta");
    for op in 0..3 {
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(250));
                match op {
                    0 => fs::write(&first, b"x"),
                    1 => fs::rename(&first, &second),
                    _ => fs::remove_file(&second),
                }
                .unwrap();
            });
            println!("op {op} {}", once(&tools, 2500)?);
            Ok::<_, String>(())
        })?;
    }
    thread::scope(|s| {
        s.spawn(|| {
            thread::sleep(Duration::from_millis(250));
            let drain = rt.revoke_local(name, "api", Duration::ZERO);
            println!("drain {}", drain.wait(wait));
        });
        println!("revoked {:?}", once(&tools, 30000));
    });
    rt.unweave(id);
    println!("{:?}", rt.resource_snapshot().native);
    Ok(())
}
