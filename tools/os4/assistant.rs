mod support;
#[allow(dead_code)]
mod usage;
use serde_json::{json, Value};
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{self, Command},
    thread,
    time::{Duration, Instant},
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_files::objects::Root;
use x_runtime::{JobPolicy, JobSupervisor, Runtime};

const NAME: &str = "workspace_helper.Assistant";
const IMAGE: &str = "workspace_helper.Assistant.xs";

fn call(t: &Tools, name: &str, input: Value) -> Value {
    let v = invoke(t, name, input);
    v.get("ok").unwrap_or_else(|| panic!("{name}: {v}")).clone()
}
fn launch(t: &Tools, op: &str) -> Value {
    call(t, "launch", json!({"operation":op}))
}
fn query(t: &Tools, name: &str) -> Value {
    call(t, name, json!({}))
}
fn finish(t: &Tools, lease: &Value) -> Value {
    let mut streams = Vec::new();
    for n in 1..=8 {
        let event = query(t, "poll");
        assert_eq!(event["lease"], *lease, "{event}");
        assert_eq!(event["sequence"], n);
        if !event["channel"].is_null() {
            streams.push(event["payload"].as_str().unwrap().to_owned());
        }
        assert_eq!(
            call(t, "acknowledge", json!({"lease":lease,"sequence":n})),
            true
        );
        // The supervisor can be ahead of the local persisted cursor after a crash.
        if event["phase"].get("completed").is_some() {
            assert_eq!(query(t, "resume")["acknowledged"], true);
            assert_eq!(query(t, "poll"), Value::Null);
            streams.sort();
            if lease["operation"] == "once" {
                assert_eq!(streams, ["YWxwaGE=", "YmV0YQ=="]);
            }
            return event["phase"].clone();
        }
    }
    panic!("missing terminal")
}

fn main() {
    let Some(mode) = env::args().nth(1) else {
        assert_eq!(fs::read("fixture").unwrap(), b"private");
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open("counter")
            .unwrap()
            .write_all(b"x")
            .unwrap();
        print!("alpha");
        std::io::stdout().flush().unwrap();
        eprint!("beta");
        thread::sleep(Duration::from_millis(if Path::new("slow").exists() {
            5000
        } else {
            50
        }));
        process::exit(7)
    };
    let exe = env::current_exe().unwrap();
    if mode == "measure" {
        let u = usage::run(Command::new(exe).arg("stress")).unwrap();
        println!(
            "{}",
            json!({"cpu_s":u.cpu.as_secs_f64(),"peak_bytes":u.memory,"stress":serde_json::from_str::<Value>(&u.output).unwrap()})
        );
        return;
    }
    let dir = env::current_dir().unwrap();
    let work = dir.join("work");
    let log = dir.join("journal");
    let foreground = mode == "foreground";
    let policy = |caller: u8| JobPolicy {
        caller: vec![caller],
        supervisor: b"service".to_vec(),
        task: "workspace".into(),
        program: exe.clone(),
        keys: vec![],
        directory: Some(("workspace".into(), work.clone())),
        supervised: !foreground,
    };
    let jobs = if mode == "create" || foreground {
        JobSupervisor::create(&log, policy(1))
    } else {
        assert!(JobSupervisor::recover(&log, policy(2)).is_err());
        JobSupervisor::recover(&log, policy(1))
    }
    .unwrap();
    let mut rt = Runtime::new().unwrap();
    rt.save_to(&dir.join("state")).unwrap();
    let allow = || {
        rt.allow_changes(
            NAME,
            "workspace",
            Root::directory(&work, Default::default()).unwrap(),
            WAIT,
        )
        .unwrap();
        rt.allow_supervisor(NAME, "supervisor", jobs.clone(), WAIT)
            .unwrap();
    };
    let drain = || assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    allow();
    let id = rt.weave(Path::new(IMAGE)).unwrap();
    drain();
    let mut t = Tools::bind(&rt, id).unwrap();
    let lease = launch(&t, "once");
    if foreground || mode == "finish" || mode == "lost" {
        if mode == "finish" {
            assert_eq!(query(&t, "resume")["acknowledged"], true);
            assert_eq!(query(&t, "poll")["sequence"], 1);
        }
        let result = finish(&t, &lease);
        assert_eq!(result["completed"]["result"]["status"]["exited"]["code"], 7);
        assert_eq!(fs::read("work/counter").unwrap(), b"x");
        if mode == "lost" {
            println!("{result}");
            std::io::stdout().flush().unwrap();
            process::exit(0)
        }
        rt.save(WAIT).unwrap();
        println!("{result}");
        return;
    }
    if mode != "stress" {
        let pending = query(&t, "poll");
        assert_eq!(pending["sequence"], 1);
        let start = Instant::now();
        while query(&t, "resume")["sequence"] != 5 {
            assert!(start.elapsed() < WAIT);
            thread::sleep(Duration::from_millis(10));
        }
        rt.save(WAIT).unwrap();
        println!("{pending}");
        std::io::stdout().flush().unwrap();
        process::exit(0)
    }
    let baseline = rt.resource_snapshot();
    assert_eq!(baseline.folders.open, 1);
    assert_eq!(baseline.programs.open, 1);
    let mut times = Vec::new();
    let start = Instant::now();
    let mut events = 0;
    for _ in 0..1000 {
        let now = Instant::now();
        let path = dir.join("next").join(IMAGE);
        let ids = rt.update(&[path]).unwrap();
        allow();
        drain();
        t = Tools::bind(&rt, ids[0]).unwrap();
        for _ in 0..4 {
            assert_eq!(query(&t, "resume")["acknowledged"], true);
        }
        for _ in 0..3 {
            assert_eq!(query(&t, "poll"), Value::Null);
            assert_eq!(launch(&t, "once"), lease);
        }
        assert_eq!(rt.resource_snapshot(), baseline);
        events += rt.take_events().len();
        times.push(now.elapsed().as_micros());
    }
    let elapsed = start.elapsed().as_secs_f64();
    times.sort();
    assert_eq!(fs::read("work/counter").unwrap(), b"x");
    fs::write("work/slow", b"").unwrap();
    let active = launch(&t, "logout");
    let timer = Instant::now();
    while fs::read("work/counter").unwrap() != b"xx" {
        assert!(timer.elapsed() < WAIT);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(rt
        .revoke_local(NAME, "workspace", Duration::ZERO)
        .wait(WAIT));
    rt.allow_changes(
        NAME,
        "workspace",
        Root::directory(&work, Default::default()).unwrap(),
        WAIT,
    )
    .unwrap();
    drain();
    let stopped = finish(&t, &active);
    assert!(stopped.to_string().contains("revoked"), "{stopped}");
    for key in ["workspace", "supervisor"] {
        assert!(rt.revoke_local(NAME, key, Duration::ZERO).wait(WAIT));
    }
    drain();
    assert_eq!(rt.resource_snapshot(), Default::default());
    println!(
        "{}",
        json!({"seconds":elapsed,"events":events,"us":[times[499],times[949],times[989],times[999]],"logout":stopped})
    );
}
