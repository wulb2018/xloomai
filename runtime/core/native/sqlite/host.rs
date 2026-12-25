//! Trusted private value provider over bounded frames, one child per grant.
use std::{
    env,
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use x_agent::{Response, Tools};
use x_runtime::{NativeAdapter, Runtime};

struct Worker(Child, std::sync::mpsc::Sender<bool>);
impl Worker {
    fn exchange(&mut self, method: usize, data: &[u8]) -> io::Result<Vec<u8>> {
        if data.len() > 1 << 20 {
            return Err(io::Error::other("request limit"));
        }
        let tx = self.0.stdin.as_mut().unwrap();
        tx.write_all(&(method as u32).to_le_bytes())?;
        tx.write_all(&(data.len() as u32).to_le_bytes())?;
        tx.write_all(data)?;
        tx.flush()?;
        let rx = self.0.stdout.as_mut().unwrap();
        let mut word = [0; 4];
        rx.read_exact(&mut word)?;
        let n = u32::from_le_bytes(word) as usize;
        if n > 1 << 20 {
            return Err(io::Error::other("reply limit"));
        }
        let mut reply = vec![0; n];
        rx.read_exact(&mut reply)?;
        Ok(reply)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.1.send(self.0.wait().is_ok_and(|s| s.success()));
    }
}

fn main() -> Result<(), String> {
    let dir = env::current_dir().unwrap();
    let name = "sqlitememory.Example";
    let xir = std::fs::read_to_string(dir.join(format!("{name}.xir"))).unwrap();
    let mut worker = None;
    let (tx, rx) = std::sync::mpsc::channel();
    let adapter = NativeAdapter::private(&xir, move |member, data| {
        if worker.is_none() {
            let child = Command::new(env!("PYTHON"))
                .args(["-I", "-B", env!("PROVIDER")])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            worker = Some(Worker(child, tx.clone()));
        }
        worker
            .as_mut()
            .unwrap()
            .exchange(member, data)
            .map_err(|e| format!("member {member}: {e}"))
    })?;
    let wait = Duration::from_secs(10);
    let rt = Runtime::new()?;
    rt.allow_native(name, "db", adapter, wait)?;
    let id = rt.weave(Path::new(&dir.join(format!("{name}.xs"))))?;
    rt.run_until(wait, |r| !r.has_pending());
    let result = Tools::bind(&rt, id).and_then(|tools| {
        match tools.call_within("sample", "{}", None, Some(wait))? {
            Response::Value(v) if v.get("ok").is_some() => Ok(v),
            Response::Value(v) => Err(format!("{v}")),
            _ => Err("unexpected draft".into()),
        }
    });
    rt.disallow(name, "db", wait)?;
    rt.unweave(id);
    println!("drained {:?}", rt.resource_snapshot().native);
    let report = result?;
    if rx.try_recv() != Ok(true) {
        return Err("private provider cleanup failed".into());
    }
    println!("{report}");
    Ok(())
}
