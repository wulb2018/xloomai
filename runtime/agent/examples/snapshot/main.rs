//! A dedicated, offline process for one transaction against a private directory.
mod platform;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    time::Duration,
};
use x_agent::{Response, Tools};
use x_runtime::Runtime;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const MAX_IMAGE: usize = 2_097_192;
const TIME: Duration = Duration::from_secs(30);

fn read(mut input: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    (&mut input)
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("input exceeds budget".into());
    }
    Ok(bytes)
}

// The deployment supplies a private directory, never a path from a record key.
fn regular(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 {
                    return Err("reparse point".into());
                }
            }
            Ok(true)
        }
        Ok(_) => Err("expected a regular file".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn call(tools: &Tools<'_>, name: &str, input: Value) -> Result<Value> {
    let Response::Value(mut reply) =
        tools.call_within(name, &input.to_string(), None, Some(TIME))?
    else {
        return Err("extension requested a draft".into());
    };
    if let Some(ok) = reply.get_mut("ok") {
        return Ok(ok.take());
    }
    Err(format!("extension {name}: {}", reply["err"]).into())
}

fn publish(dir: &Path, data: &Path, bytes: &[u8]) -> Result<()> {
    let temp = dir.join("snapshot.pending");
    // A previous writer may have died before rename. Only the published
    // name is authoritative. Never truncate an existing file or follow a link.
    if regular(&temp)? {
        fs::remove_file(&temp)?;
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&temp)?;
    let write = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = write.and_then(|_| platform::publish(&temp, data)) {
        let _ = fs::remove_file(&temp);
        return Err(e.into());
    }
    Ok(())
}

enum Request {
    Read,
    Create,
    Upgrade(Vec<u8>),
    Commit(i64, Value),
}
fn request(args: &[String]) -> Result<Request> {
    match args {
        [s] if s == "snapshot" => Ok(Request::Read),
        [s] if s == "create" => Ok(Request::Create),
        [s] if s == "upgrade" => Ok(Request::Upgrade(read(io::stdin().lock(), MAX_IMAGE)?)),
        [s, revision] if s == "commit" => {
            let expected = revision.parse::<i64>()?;
            if expected < 0 || expected == i64::MAX {
                return Err("invalid revision".into());
            }
            let changes: Value = serde_json::from_slice(&read(io::stdin().lock(), 2 << 20)?)?;
            if changes.as_array().is_none_or(|v| v.len() > 127) {
                return Err("expected up to 127 changes".into());
            }
            Ok(Request::Commit(expected, changes))
        }
        _ => Err("expected create | snapshot | upgrade | commit REVISION".into()),
    }
}

fn transaction(tools: &Tools<'_>, dir: &Path, req: Request) -> Result<Value> {
    let lock = dir.join("snapshot.lock");
    regular(&lock)?;
    let guard = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)?;
    guard.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => io::Error::new(io::ErrorKind::WouldBlock, "snapshot busy"),
        fs::TryLockError::Error(e) => e,
    })?;
    let data = dir.join("snapshot.xkv2");
    let exists = regular(&data)?;
    let (encoded, revision) = match req {
        Request::Create | Request::Upgrade(_) if exists => return Err("already exists".into()),
        Request::Create => (call(tools, "create", json!({}))?, 0),
        Request::Upgrade(old) => (
            call(tools, "convert", json!({"image":STANDARD.encode(old)}))?,
            0,
        ),
        Request::Read | Request::Commit(..) => {
            if !exists {
                return Err("snapshot missing".into());
            }
            let current = STANDARD.encode(read(File::open(&data)?, MAX_IMAGE)?);
            if let Request::Commit(expected, changes) = req {
                // The X package checks expected against this exact locked image.
                (
                    call(
                        tools,
                        "commit",
                        json!({"image":current,"expected":expected,"changes":changes}),
                    )?,
                    expected + 1,
                )
            } else {
                return call(tools, "snapshot", json!({"image":current}));
            }
        }
    };
    let bytes = STANDARD.decode(encoded.as_str().ok_or("expected bytes")?)?;
    if bytes.len() > MAX_IMAGE {
        return Err("snapshot exceeds budget".into());
    }
    let check = call(tools, "snapshot", json!({"image":encoded}))?;
    if check["revision"].as_i64() != Some(revision) {
        return Err("revision mismatch".into());
    }
    publish(dir, &data, &bytes)?;
    Ok(json!({"revision":revision}))
}

fn main() -> Result<()> {
    #[cfg(windows)]
    let _job = platform::limit()?;
    #[cfg(unix)]
    platform::limit()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [image, root, rest @ ..] = args.as_slice() else {
        return Err("expected IMAGE PRIVATE_DIRECTORY COMMAND".into());
    };
    let dir = Path::new(root).canonicalize()?;
    if !dir.is_dir() {
        return Err("expected private directory".into());
    }
    let req = request(rest)?;
    let rt = Runtime::new()?;
    rt.set_parallelism(1);
    let id = rt.weave(Path::new(image))?;
    if rt
        .image_info(id)
        .is_none_or(|i| i.strand != "toolbox.Toolbox" || i.version != 1)
        || !rt.run_until(TIME, |r| !r.has_pending())
    {
        return Err("expected ready toolbox.Toolbox".into());
    }
    let tools = Tools::bind(&rt, id)?.with_read_limit(8 << 20);
    println!("{}", transaction(&tools, &dir, req)?);
    Ok(())
}
