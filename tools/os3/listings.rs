//! L16. Only the scratch writer mutates files. X gets read-only Changes and two pipes.
use serde_json::{json, Value};
#[cfg(unix)]
use std::os::unix::{ffi::OsStringExt, io::OwnedFd as Owned};
#[cfg(windows)]
use std::os::windows::{ffi::OsStringExt, io::OwnedHandle as Owned};
use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::Path,
    thread,
    time::Duration,
};
use x_agent::{Response, Tools};
use x_files::objects::Root;
use x_runtime::{Console, Runtime};

const WAIT: Duration = Duration::from_secs(6);
const OWNER: &str = "listings.Listings";

fn invoke(tools: &Tools, name: &str) -> Value {
    let v = match tools.call_within(name, "{}", None, Some(WAIT)).unwrap() {
        Response::Value(v) => v,
        Response::Draft(d) => {
            let v = d.value().clone();
            d.permit().unwrap().commit().unwrap();
            v
        }
    };
    v.get("ok").unwrap_or_else(|| panic!("{v}")).clone()
}

fn main() {
    let root = Path::new("granted");
    fs::create_dir(root).unwrap();
    #[cfg(unix)]
    let raw = OsString::from_vec(vec![b'm', 0xff]);
    #[cfg(windows)]
    let raw = OsString::from_wide(&[109, 0xd800]);
    fs::write(root.join(&raw), b"a").unwrap();
    fs::write(root.join("slot"), b"old").unwrap();
    fs::write(root.join("away"), b"keep").unwrap();
    let rt = Runtime::new().unwrap();
    let access = Root::directory(&root.canonicalize().unwrap(), Default::default()).unwrap();
    rt.allow_changes(OWNER, "feed", access, WAIT).unwrap();
    let (mut ready, output) = io::pipe().unwrap();
    let (input, mut ack) = io::pipe().unwrap();
    rt.allow_console(
        OWNER,
        "console",
        Console {
            input: Some(Owned::from(input).into()),
            output: Some(Owned::from(output).into()),
            diagnostic: None,
        },
        WAIT,
    )
    .unwrap();
    let id = rt.weave(Path::new("listings.Listings.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();
    let before = invoke(&tools, "capture");
    assert_eq!(rt.resource_snapshot().readers, Default::default());
    fs::write(root.join(&raw), b"offline").unwrap();
    fs::rename(root.join("away"), "saved-away").unwrap();
    fs::write(root.join("extra"), b"extra").unwrap();
    let writer = thread::spawn(move || {
        let mut signal = [0];
        ready.read_exact(&mut signal).unwrap();
        assert_eq!(signal, [b'!']);
        fs::rename(root.join("slot"), "saved-slot").unwrap();
        fs::write(root.join("slot"), b"replaced").unwrap();
        for i in 0..6 {
            fs::write(root.join(format!("item{i}")), [i as u8]).unwrap();
        }
        ack.write_all(b"!").unwrap();
    });
    let batch = invoke(&tools, "batch");
    writer.join().unwrap();
    for key in ["feed", "console"] {
        assert!(rt.revoke_local(OWNER, key, Duration::ZERO).wait(WAIT));
    }
    assert_eq!(rt.resource_snapshot(), Default::default());
    println!("{}", json!({"before":before,"batch":batch}));
}
