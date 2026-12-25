//! L14: only the probe's anonymous pipes and its private terminal.
use serde_json::{json, Value};
#[cfg(unix)]
use std::os::fd::OwnedFd as Owned;
#[cfg(windows)]
use std::os::windows::io::OwnedHandle as Owned;
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use x_agent::{Response, Tools};
use x_runtime::{Console, Runtime, Zone};

const WAIT: Duration = Duration::from_secs(5);
const NAME: &str = "streams.Probe";

fn call(tools: &Tools, name: &str, args: Value) -> Value {
    match tools
        .call_within(name, &args.to_string(), None, Some(WAIT))
        .unwrap_or_else(|reason| panic!("{name}: {reason}"))
    {
        Response::Value(v) => v,
        Response::Draft(d) => {
            let v = d.value().clone();
            d.permit().unwrap().commit().unwrap();
            v
        }
    }
}

fn bind(rt: &Runtime, input: File, output: Option<File>) -> Tools<'_> {
    rt.allow_console(
        NAME,
        "console",
        Console {
            input: Some(input),
            output,
            diagnostic: None,
        },
        WAIT,
    )
    .unwrap();
    let mut zone = Zone {
        name: "Test/Shift".into(),
        version: "fixture-1".into(),
        start: 1735689600000000000,
        end: 1830297600000000000,
        initial: 60,
        transitions: vec![(1774746000000000000, 120), (1792890000000000000, 60)],
    };
    if let Some(n) = std::env::args().nth(2) {
        zone.transitions.truncate(n.parse().unwrap());
    }
    rt.allow_clock(NAME, "clock", vec![zone], WAIT).unwrap();
    let id = rt.weave(Path::new("streams.Probe.xs")).unwrap();
    Tools::bind(rt, id).unwrap()
}

fn revoke(rt: &Runtime, key: &str) {
    assert!(rt.revoke_local(NAME, key, Duration::ZERO).wait(WAIT));
}

fn pipes() -> Value {
    let rt = Runtime::new().unwrap();
    let (input, mut writer) = io::pipe().unwrap();
    let (mut reader, output) = io::pipe().unwrap();
    let tools = bind(
        &rt,
        Owned::from(input).into(),
        Some(Owned::from(output).into()),
    );
    let bytes = "中".as_bytes();
    writer.write_all(&bytes[..1]).unwrap();
    let read = || call(&tools, "fragment", json!({"hidden":false}));
    let first = read();
    writer.write_all(&bytes[1..]).unwrap();
    drop(writer);
    let rest = read();
    let eof = read();
    assert_eq!(first, json!({"ok":{"data":"5A==","eof":false}}));
    assert_eq!(rest, json!({"ok":{"data":"uK0=","eof":false}}));
    assert_eq!(eof, json!({"ok":{"data":"","eof":true}}));
    assert_eq!(call(&tools, "line", json!({})), json!({"ok":4}));
    let mut line = [0; 4];
    reader.read_exact(&mut line).unwrap();
    assert_eq!(&line, "中\n".as_bytes());
    let started = Instant::now();
    assert_eq!(call(&tools, "delay", json!({})), json!({"ok":true}));
    assert!(started.elapsed() >= Duration::from_millis(10));
    let sink = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let sent = call(&tools, "large", json!({"data":"QUFB".repeat(65536)}));
    let n = sent["ok"].as_u64().unwrap() as usize;
    assert!((1..=196608).contains(&n));
    revoke(&rt, "console");
    revoke(&rt, "clock");
    assert_eq!(rt.resource_snapshot(), Default::default());
    drop(tools);
    drop(rt);
    let received = sink.join().unwrap();
    assert_eq!(received.len(), n);
    assert!(received.iter().all(|&b| b == b'A'));
    json!({"read":[1,2,0],"redirected":line,"requested":196608,"written":n,"deadline":true})
}

#[cfg(unix)]
fn mode(input: &File) -> u32 {
    use std::os::fd::AsRawFd;
    let mut t = std::mem::MaybeUninit::uninit();
    // SAFETY: a successful tcgetattr initializes t for the open private PTY.
    unsafe {
        assert_eq!(libc::tcgetattr(input.as_raw_fd(), t.as_mut_ptr()), 0);
        t.assume_init().c_lflag
    }
}

#[cfg(windows)]
fn mode(input: &File) -> u32 {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleMode(h: *mut std::ffi::c_void, mode: *mut u32) -> i32;
    }
    let mut value = 0;
    // SAFETY: the console file and the output DWORD live across the call.
    assert_ne!(
        unsafe { GetConsoleMode(input.as_raw_handle(), &mut value) },
        0
    );
    value
}

fn terminal(rt: &Runtime) -> Value {
    #[cfg(windows)]
    let (path, echo) = ("CONIN$", 4);
    #[cfg(unix)]
    let (path, echo) = ("/proc/self/fd/0", libc::ECHO);
    let input = File::options().read(true).write(true).open(path).unwrap();
    let before = mode(&input);
    assert_ne!(before & echo, 0);
    let tools = bind(rt, input.try_clone().unwrap(), None);
    let during = thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while mode(&input) & echo != 0 {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(1));
            }
            let sample = mode(&input);
            assert_eq!(sample & echo, 0);
            revoke(rt, "console");
            sample
        });
        let result = tools.call_within("fragment", r#"{"hidden":true}"#, None, Some(WAIT));
        assert!(result.is_err());
        watch.join().unwrap()
    });
    assert_eq!(mode(&input), before);
    json!({"echo_modes":[before,during,mode(&input)]})
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("pipes") {
        println!("{}", pipes());
        return;
    }
    let rt = Runtime::new().unwrap();
    let result = match std::env::args().nth(1).as_deref() {
        Some("zone") => {
            let (input, _writer) = io::pipe().unwrap();
            let tools = bind(&rt, Owned::from(input).into(), None);
            let count = tools.call_within("count", "{}", None, Some(WAIT));
            let result = match count {
                Ok(Response::Value(v)) => v,
                Err(reason) => json!({"failure":reason}),
                _ => panic!("unexpected draft"),
            };
            if result == json!({"ok":2}) {
                assert_eq!(call(&tools, "rules", json!({})), json!({"ok":true}));
            }
            revoke(&rt, "console");
            result
        }
        Some("private-terminal") => terminal(&rt),
        _ => panic!("use streams.py"),
    };
    revoke(&rt, "clock");
    assert_eq!(rt.resource_snapshot(), Default::default());
    println!("{result}");
}
