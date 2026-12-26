//! The same binary is the only program granted to the fixture.
mod support;
use serde_json::json;
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::Path,
    process::{self, Command},
    thread,
    time::{Duration, Instant},
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::Runtime;

fn helper(mode: &str) {
    match mode {
        "early" => process::exit(23),
        "dual" => thread::scope(|s| {
            s.spawn(|| io::stdout().write_all(&vec![b'A'; 524288]).unwrap());
            io::stderr().write_all(&vec![b'B'; 524288]).unwrap();
        }),
        "tree" => {
            let mut child = Command::new(env::current_exe().unwrap())
                .arg("leaf")
                .spawn()
                .unwrap();
            child.wait().unwrap();
        }
        "leaf" => {
            println!("leaf");
            io::stdout().flush().unwrap();
            thread::sleep(Duration::from_secs(8));
            println!("survived");
        }
        "terminal" => {
            assert!(io::stdin().is_terminal() && io::stdout().is_terminal());
            thread::sleep(Duration::from_millis(250));
            println!("pty");
        }
        _ => panic!("unexpected helper mode"),
    }
}

fn main() {
    if let Some(mode) = env::args().nth(1) {
        if mode != "--private-pids" {
            return helper(&mode);
        }
    }
    let rt = Runtime::new().unwrap();
    let owner = "session.Probe";
    rt.allow_sessions(
        owner,
        "sessions",
        &env::current_exe().unwrap(),
        vec![],
        false,
        WAIT,
    )
    .unwrap();
    let id = rt.weave(Path::new("session.Probe.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();
    let run = |mode: &str, strict: bool, prior: i64| {
        invoke(
            &tools,
            "run",
            json!({"mode":mode,"windows":cfg!(windows),"strict":strict,"prior":prior}),
        )
    };
    let mut results = json!({});
    #[cfg(target_os = "linux")]
    if env::args().nth(1).as_deref() == Some("--private-pids") {
        // The counter is per PID namespace. Never touch it in the invoking namespace.
        let ns = std::fs::read_link("/proc/self/ns/pid").unwrap();
        assert_eq!(process::id(), 1);
        assert_eq!(std::fs::read_link("/proc/self").unwrap(), Path::new("1"));
        assert_ne!(ns, Path::new(&env::args().nth(2).unwrap()));
        // Initialize the worker pool before measuring child PID allocation.
        assert!(run("early", false, 0)["ok"]["pid"].is_number());
        let mut pids = Vec::new();
        for mode in ["early", "dual"] {
            std::fs::write("/proc/sys/kernel/ns_last_pid", "20000").unwrap();
            let r = run(mode, false, pids.last().copied().unwrap_or(0));
            let result = &r["ok"];
            let pid = result["pid"].as_i64().unwrap_or_else(|| panic!("{r}"));
            assert_eq!(
                result["done"]["status"]["exited"]["code"],
                if mode == "early" { 23 } else { 0 }
            );
            assert_eq!(result["done"]["out_cut"], mode == "dual");
            pids.push(pid);
        }
        results["reused"] = json!(pids);
    }
    if cfg!(unix) {
        results["strict"] = run("early", true, 0);
    }
    let mut prior = 0;
    let redirected = (io::stdin().is_terminal(), io::stdout().is_terminal());
    for mode in ["dual", "early", "tree", "terminal", "early"] {
        let start = Instant::now();
        let r = run(mode, false, prior);
        prior = r["ok"]["pid"].as_i64().unwrap_or_else(|| panic!("{r}"));
        assert_eq!(
            (io::stdin().is_terminal(), io::stdout().is_terminal()),
            redirected
        );
        if mode == "tree" {
            assert!(start.elapsed() < Duration::from_secs(6));
        }
        if results.get(mode).is_some() {
            assert_eq!(results[mode]["ok"]["done"], r["ok"]["done"]);
        }
        results[mode] = r;
        assert_eq!(rt.resource_snapshot().readers, Default::default());
    }
    assert!(rt
        .revoke_local(owner, "sessions", Duration::ZERO)
        .wait(WAIT));
    assert_eq!(rt.resource_snapshot(), Default::default());
    println!("{results}");
}
