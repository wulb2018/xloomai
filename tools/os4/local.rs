mod support;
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
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::{Console, LocalPort, Runtime, ViewObject, ViewPolicy};

fn main() {
    let file = File::create_new("sample").unwrap();
    (&file).write_all(b"abcdef").unwrap();
    let object = ViewObject::new(file.try_clone().unwrap()).unwrap();
    let rt = Runtime::new().unwrap();
    let name = "local.Probe";
    rt.allow_views(
        name,
        "views",
        ViewPolicy {
            object,
            bound: true,
            shared: true,
            update: false,
            offer: false,
            receive: false,
        },
        WAIT,
    )
    .unwrap();
    let (mut ready, output) = io::pipe().unwrap();
    let (input, mut ack) = io::pipe().unwrap();
    rt.allow_console(
        name,
        "barrier",
        Console {
            input: Some(Owned::from(input).into()),
            output: Some(Owned::from(output).into()),
            diagnostic: None,
        },
        WAIT,
    )
    .unwrap();
    let grant = || {
        let (a, b) = LocalPort::pair().unwrap();
        rt.allow_links(name, "client", a, WAIT).unwrap();
        rt.allow_links(name, "server", b, WAIT).unwrap();
    };
    let revoke = |key| {
        assert!(rt
            .revoke_local(name, key, std::time::Duration::ZERO)
            .wait(WAIT))
    };
    grant();
    let id = rt.weave(Path::new("local.Probe.xs")).unwrap();
    assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    let tools = Tools::bind(&rt, id).unwrap();
    let (native, other) = if cfg!(windows) {
        ("named_pipe", "unix_socket")
    } else {
        ("unix_socket", "named_pipe")
    };
    let pair = |backend, role| invoke(&tools, "roundtrip", json!({"backend":backend,"role":role}));
    for failed in [pair(other, "connect"), pair(native, "accept")] {
        assert_eq!(failed["err"]["kind"], "permission_denied", "{failed}");
    }
    let first = pair(native, "connect");
    assert!(
        first["ok"]["principal"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{first}"
    );
    assert!(pair(native, "connect").get("err").is_some());
    revoke("client");
    revoke("server");
    grant();
    assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    let second = pair(native, "connect");
    assert_eq!(first["ok"]["principal"], second["ok"]["principal"]);
    assert_ne!(first["ok"]["incarnation"], second["ok"]["incarnation"]);
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some("--identities") {
        let mut foreign = second["ok"].clone();
        if let Some(subject) = std::env::args().nth(2) {
            foreign["principal"] = json!(subject);
            assert_eq!(
                invoke(
                    &tools,
                    "accepts",
                    json!({"current":second["ok"],"reply":foreign})
                ),
                false
            );
        }
        println!("{}", second["ok"]["principal"]);
    }
    for (reply, accepted) in [(&first, false), (&second, true)] {
        assert_eq!(
            invoke(
                &tools,
                "accepts",
                json!({"current":second["ok"],"reply":reply["ok"]})
            ),
            accepted
        );
    }
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some("--identities") {
        revoke("client");
        revoke("server");
        grant();
        assert!(rt.run_until(WAIT, |r| !r.has_pending()));
        let result = invoke(&tools, "partial", json!({"backend":native}));
        assert_eq!(
            result,
            json!({"ok":["timed_out",{"unexpected_eof":{"available":null}}]})
        );
    }
    let writer = thread::spawn(move || {
        let mut signal = [0];
        ready.read_exact(&mut signal).unwrap();
        assert_eq!(signal, [b'!']);
        file.set_len(2).unwrap();
        ack.write_all(b"!").unwrap();
    });
    assert_eq!(invoke(&tools, "truncate", json!({})), json!({"ok":true}));
    writer.join().unwrap();
    assert_eq!(std::fs::read("sample").unwrap(), b"ab");
    let frames: Vec<Value> = ["AQA=", "AABAAA==", "AQBAAA=="]
        .iter()
        .map(|s| invoke(&tools, "frame", json!({"header":s})))
        .collect();
    assert_eq!(
        frames,
        json!([null, 4194304, null]).as_array().unwrap().clone()
    );
    for key in ["client", "server", "barrier", "views"] {
        revoke(key);
    }
    assert_eq!(rt.resource_snapshot(), Default::default());
    println!(
        "{}",
        json!({"backend":native,"headers":frames,"rotated":true,"snapshot":"bcde","remaining":"ab"})
    );
}
