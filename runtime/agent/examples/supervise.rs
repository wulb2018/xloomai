//! Single-principal resident embedding. Only a trusted broker owns stdin/stdout.
//! The principal, program, image, plan, and roots are fixed before any tool call.
use serde_json::{json, Value};
use std::{
    env,
    io::{self, BufRead, Read, Write},
    path::Path,
    time::Duration,
};
use x_agent::{Response, Tools};
use x_files::objects::{Rights, Root};
use x_runtime::{Allow, JobPolicy, JobSupervisor, Runtime};

const WAIT: Duration = Duration::from_secs(5);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [mode, home, image, name, caller, domain, task, program] = args.as_slice() else {
        return Err("create|recover HOME IMAGE STRAND CALLER DOMAIN TASK PROGRAM".into());
    };
    let base = Path::new(home).canonicalize()?;
    let receipts = base.join("receipts");
    let work = base.join("work");
    let log = base.join("journal");
    let policy = JobPolicy {
        caller: caller.as_bytes().to_vec(),
        supervisor: domain.as_bytes().to_vec(),
        task: task.clone(),
        program: Path::new(program).canonicalize()?,
        keys: vec![],
        directory: Some(("work".into(), work.clone())),
        supervised: true,
    };
    let jobs = match mode.as_str() {
        "create" => JobSupervisor::create(&log, policy)?,
        "recover" => JobSupervisor::recover(&log, policy)?,
        _ => return Err("expected create or recover".into()),
    };
    let rt = Runtime::new()?;
    let folder = |key: &str, dir| {
        rt.allow(
            name,
            key,
            Allow::Folder {
                dir,
                can_write: false,
            },
            false,
            WAIT,
        )
    };
    folder("receipts", receipts.clone())?;
    folder("work", work.clone())?;
    let rights = Rights {
        write: true,
        delete: true,
        ..Default::default()
    };
    rt.allow_files(name, "files", Root::directory(&receipts, rights)?, WAIT)?;
    rt.allow_supervisor(name, "supervisor", jobs.clone(), WAIT)?;
    let id = rt.weave(Path::new(image))?;
    if !rt.run_until(WAIT, |r| !r.has_pending()) {
        return Err("activation timeout".into());
    }
    let tools = Tools::bind(&rt, id)?;
    let result = serve(&rt, &tools, &jobs, name);
    // The broker owns this pipe. Its loss shuts the service down, even if
    // an I/O failure occurred in the middle of returning a response.
    let mut drained = true;
    for key in ["work", "supervisor"] {
        drained &= rt.revoke_local(name, key, Duration::ZERO).wait(WAIT);
    }
    if !drained {
        return Err("drain timeout".into());
    }
    result
}

fn serve(rt: &Runtime, tools: &Tools<'_>, jobs: &JobSupervisor, name: &str) -> Result<()> {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    loop {
        let mut line = String::new();
        if stdin.by_ref().take(1 << 20).read_line(&mut line)? == 0 {
            break;
        }
        if !line.ends_with('\n') {
            return Err("oversized or incomplete request".into());
        }
        let answer = (|| -> Result<Value> {
            let request: Value = serde_json::from_str(&line)?;
            match request["op"].as_str() {
                Some("call") => {
                    let name = request["tool"].as_str().ok_or("tool required")?;
                    let Response::Value(v) =
                        tools.call_within(name, &request["args"].to_string(), None, Some(WAIT))?
                    else {
                        return Err("draft unsupported".into());
                    };
                    Ok(v)
                }
                Some("heartbeat") => {
                    Ok(json!({"age_ms":jobs.heartbeat_age().map(|d|d.as_millis())}))
                }
                Some("revoke") => {
                    let key = match request["key"].as_str() {
                        Some(k @ ("work" | "supervisor")) => k,
                        _ => return Err("unknown key".into()),
                    };
                    let drain = rt.revoke_local(name, key, Duration::ZERO);
                    Ok(json!({"closed":drain.is_closed(),"drained":drain.wait(WAIT)}))
                }
                _ => Err("unknown broker operation".into()),
            }
        })()
        .unwrap_or_else(|e| json!({"broker_error":e.to_string()}));
        writeln!(stdout, "{answer}")?;
        stdout.flush()?;
    }
    Ok(())
}
