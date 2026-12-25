//! Read-only permission for a fresh private directory; observe the host counters.
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use x_agent::{Response, Tools};
use x_runtime::{Allow, Runtime};

const LIMIT: Duration = Duration::from_secs(4);

fn await_state(mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < end, "state deadline");
        thread::sleep(Duration::from_millis(1));
    }
}

fn observe(case: &str, both: &std::sync::Barrier) -> Value {
    fs::create_dir(case).unwrap();
    let dir = fs::canonicalize(case).unwrap();
    let input = dir.join("input");
    let old = dir.join("old");
    fs::write(&input, b"abcd").unwrap();
    let rt = Runtime::new().unwrap();
    rt.allow(
        "reader.Meter",
        "files",
        Allow::Folder {
            dir,
            can_write: false,
        },
        false,
        LIMIT,
    )
    .unwrap();
    let id = rt.weave(Path::new("reader.Meter.xs")).unwrap();
    let baseline = rt.resource_snapshot();
    let call = |follow, limit| -> Result<Value, String> {
        let tools = Tools::bind(&rt, id)?;
        match tools.call_within(
            "probe",
            &json!({"follow":follow}).to_string(),
            None,
            Some(limit),
        )? {
            Response::Value(v) => Ok(v),
            _ => panic!("unexpected draft"),
        }
    };
    let normal = call(false, LIMIT).unwrap();
    assert_eq!(normal, json!({"ok":22}));
    assert_eq!(baseline.readers, Default::default());
    let lock = fs::File::open(&input).unwrap();
    lock.try_lock_shared().unwrap();
    let other = fs::OpenOptions::new().write(true).open(&input).unwrap();
    assert!(matches!(
        other.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    let result = thread::scope(|scope| {
        let worker = scope.spawn(|| {
            call(
                true,
                if case == "cancel" {
                    Duration::from_millis(500)
                } else {
                    LIMIT
                },
            )
        });
        await_state(|| rt.resource_snapshot().readers.active == 1);
        assert_eq!(rt.resource_snapshot().readers.quota_used, 1);
        both.wait();
        lock.unlock().unwrap();
        match case {
            "shrink" => {
                fs::rename(&input, &old).unwrap();
                fs::write(&input, b"replacement").unwrap();
                fs::OpenOptions::new()
                    .write(true)
                    .open(&old)
                    .unwrap()
                    .set_len(1)
                    .unwrap();
            }
            "revoke" => {
                let drain = rt.revoke_local("reader.Meter", "files", Duration::ZERO);
                assert!(drain.wait(LIMIT));
            }
            "cancel" => {}
            _ => unreachable!(),
        }
        worker.join().unwrap()
    });
    await_state(|| {
        let snapshot = rt.resource_snapshot();
        snapshot.readers == baseline.readers && snapshot.folders.work == 0
    });
    let outcome = match case {
        "shrink" => {
            let value = result.unwrap();
            assert_eq!(value, json!({"ok":21}));
            value
        }
        "cancel" => {
            let error = result.unwrap_err();
            assert!(error.contains("取消"), "{error}");
            assert_eq!(call(false, LIMIT).unwrap(), normal);
            json!("cancelled")
        }
        _ => match result {
            Ok(value) => {
                assert!(value.get("err").is_some(), "{value}");
                json!("revoked")
            }
            Err(error) => {
                assert!(error.contains("取消"), "{error}");
                json!("revoked")
            }
        },
    };
    assert!(rt
        .revoke_local("reader.Meter", "files", Duration::ZERO)
        .wait(LIMIT));
    await_state(|| rt.resource_snapshot().folders == Default::default());
    assert_eq!(rt.resource_snapshot().readers, Default::default());
    other.try_lock().unwrap();
    other.unlock().unwrap();
    json!({"case":case,"normal":normal,"outcome":outcome,"drained":true,"shared_lock":true})
}

fn timings(mut operation: impl FnMut() -> u64) -> Vec<u128> {
    (0..110)
        .filter_map(|i| {
            let start = Instant::now();
            let result = operation();
            let ns = start.elapsed().as_nanos();
            assert_eq!(result, 22);
            (i >= 10).then_some(ns)
        })
        .collect()
}

fn benchmark(single: bool) -> Value {
    use std::io::{Read, Seek};
    let dir = fs::canonicalize("bench").unwrap();
    let path = dir.join("input");
    let folder = x_files::Folder::open(&dir, false).unwrap();
    let rt = Runtime::new().unwrap();
    rt.allow(
        "reader.Meter",
        "files",
        Allow::Folder {
            dir,
            can_write: false,
        },
        false,
        LIMIT,
    )
    .unwrap();
    let id = rt.weave(Path::new("reader.Meter.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();
    let public = || {
        let Response::Value(value) = tools
            .call_within("probe", r#"{"follow":false}"#, None, Some(LIMIT))
            .unwrap()
        else {
            panic!("draft")
        };
        value["ok"].as_u64().unwrap()
    };
    if single {
        return json!(public());
    }
    let raw = timings(|| {
        let mut f = fs::File::open(&path).unwrap();
        let n = f.read(&mut [0; 2]).unwrap();
        f.stream_position().unwrap() * 10 + n as u64
    });
    let bound = timings(|| {
        let mut f = folder.open_reader("input", &[]).unwrap();
        let n = f.read(2).unwrap().bytes.len();
        f.position() * 10 + n as u64
    });
    let package = timings(public);
    assert!(rt
        .revoke_local("reader.Meter", "files", Duration::ZERO)
        .wait(LIMIT));
    assert_eq!(rt.resource_snapshot().readers, Default::default());
    json!({"rust":raw,"x_files":bound,"public_x":package})
}

fn usage() -> Value {
    fs::create_dir("usage").unwrap();
    let dir = fs::canonicalize("usage").unwrap();
    fs::write(dir.join("input"), b"abcd").unwrap();
    let rt = Runtime::new().unwrap();
    let program = "process_status.Version";
    rt.allow(
        program,
        "app",
        Allow::Program(std::env::current_exe().unwrap()),
        false,
        LIMIT,
    )
    .unwrap();
    rt.allow(
        "reader.Meter",
        "files",
        Allow::Folder {
            dir,
            can_write: false,
        },
        false,
        LIMIT,
    )
    .unwrap();
    let f = rt.weave(Path::new("reader.Meter.xs")).unwrap();
    let p = rt.weave(Path::new("process_status.Version.xs")).unwrap();
    let files = Tools::bind(&rt, f).unwrap();
    let process = Tools::bind(&rt, p).unwrap();
    let baseline = rt.resource_snapshot();
    assert_eq!((baseline.folders.open, baseline.programs.open), (1, 1));
    let mut exits = 0;
    for i in 0..1000 {
        let Response::Value(data) = files
            .call_within("probe", r#"{"follow":false}"#, None, Some(LIMIT))
            .unwrap()
        else {
            panic!("draft")
        };
        assert_eq!(data, json!({"ok":22}));
        if i % 100 == 0 {
            let Response::Value(exit) = process
                .call_within("status", "{}", None, Some(LIMIT))
                .unwrap()
            else {
                panic!("draft")
            };
            assert_eq!(exit, json!({"ok":{"exited":{"code":0}}}));
            exits += 1;
        }
        await_state(|| rt.resource_snapshot() == baseline);
    }
    assert!(rt.revoke_local(program, "app", Duration::ZERO).wait(LIMIT));
    assert_eq!(rt.resource_snapshot().folders, baseline.folders);
    assert!(rt
        .revoke_local("reader.Meter", "files", Duration::ZERO)
        .wait(LIMIT));
    await_state(|| rt.resource_snapshot() == Default::default());
    json!({"file_calls":1000,"child_calls":exits,"baseline_after_each":true,"final_zero":true})
}

fn main() {
    if let Some(mode) = std::env::args().nth(1) {
        if mode == "--version" {
            println!("local probe");
            return;
        }
        if mode == "usage" {
            println!("{}", usage());
            return;
        }
        assert!(matches!(mode.as_str(), "single" | "bench"));
        println!("{}", benchmark(mode == "single"));
        return;
    }
    let both = std::sync::Barrier::new(2);
    let results = thread::scope(|scope| {
        let a = scope.spawn(|| observe("revoke", &both));
        let b = observe("shrink", &both);
        [
            a.join().unwrap(),
            b,
            observe("cancel", &std::sync::Barrier::new(1)),
        ]
    });
    println!("{}", json!(results));
}
