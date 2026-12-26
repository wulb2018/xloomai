//! Host-selected stores. Slot and namespace are fixed at registration.
use super::{Backend, Failure, Reference, Result, Storage};
use crate::{Keys, Secret};
use std::{collections::BTreeMap, sync::Mutex};
#[derive(Default)]
pub struct MemoryStore(Mutex<BTreeMap<(String, i64), (Secret, String)>>);
impl Storage for MemoryStore {
    fn read(&self, r: &Reference) -> Result<Secret> {
        let s = self.0.lock().map_err(|_| Failure::Unavailable)?;
        let (v, target) = s
            .get(&(r.slot.clone(), r.generation))
            .ok_or(Failure::Missing)?;
        if target != &r.binding.target {
            return Err(Failure::Denied);
        }
        Ok(Secret::new(v.expose().to_owned()))
    }
    fn create(&self, r: &Reference, v: &Secret) -> Result<()> {
        let mut s = self.0.lock().map_err(|_| Failure::Unavailable)?;
        let key = (r.slot.clone(), r.generation);
        if s.contains_key(&key) {
            return Err(Failure::Changed);
        }
        s.insert(
            key,
            (Secret::new(v.expose().to_owned()), r.binding.target.clone()),
        );
        Ok(())
    }
    fn discard(&self, r: &Reference) -> Result<()> {
        let mut s = self.0.lock().map_err(|_| Failure::Unavailable)?;
        let k = (r.slot.clone(), r.generation);
        if s.get(&k).is_none_or(|(_, t)| t != &r.binding.target) {
            return Err(Failure::Changed);
        }
        s.remove(&k);
        Ok(())
    }
}
/// One exclusive host namespace per journal. Generation one is the original
/// key; new entries use reserved names in the same group.
pub struct SystemStore {
    group: String,
    backend: Backend,
}
impl SystemStore {
    pub fn new(group: &str, backend: Backend) -> Result<Self> {
        x_xir::check_key_name(group).map_err(|_| Failure::Invalid)?;
        if !(backend == Backend::Platform
            || cfg!(target_os = "linux") && backend == Backend::RestrictedFile)
        {
            return Err(Failure::Unavailable);
        }
        Ok(Self {
            group: group.into(),
            backend,
        })
    }
    fn name(&self, r: &Reference) -> Result<String> {
        if r.generation < 1 || r.backend != self.backend || r.slot.starts_with("xvault-") {
            return Err(Failure::Invalid);
        }
        let key = if r.generation == 1 {
            r.slot.clone()
        } else {
            format!("xvault-{}-{}", r.slot, r.generation)
        };
        x_xir::check_key_name(&key).map_err(|_| Failure::Invalid)?;
        Ok(key)
    }
    fn keys(&self) -> Result<Keys> {
        Keys::open(&self.group).map_err(|_| Failure::Unavailable)
    }
}
impl Storage for SystemStore {
    fn read(&self, r: &Reference) -> Result<Secret> {
        let name = self.name(r)?;
        #[cfg(target_os = "linux")]
        if self.backend == Backend::Platform {
            return self.secret_service("read", &name, &r.binding.target, None);
        }
        #[cfg(windows)]
        let (secret, target) = self.keys()?.0.vault_read(&name)?;
        #[cfg(not(windows))]
        let (secret, target) = self
            .keys()?
            .get(&name)
            .map_err(|_| Failure::Unavailable)?
            .ok_or(Failure::Missing)?;
        crate::content(secret.expose()).map_err(|_| Failure::Invalid)?;
        if target != r.binding.target {
            return Err(Failure::Denied);
        }
        Ok(secret)
    }
    fn create(&self, r: &Reference, v: &Secret) -> Result<()> {
        let name = self.name(r)?;
        crate::content(v.expose()).map_err(|_| Failure::Invalid)?;
        #[cfg(target_os = "linux")]
        if self.backend == Backend::Platform {
            return self
                .secret_service("create", &name, &r.binding.target, Some(v))
                .map(drop);
        }
        if crate::check(&name, &r.binding.target).ok().as_ref() != Some(&r.binding.target) {
            return Err(Failure::Invalid);
        }
        self.keys()?
            .0
            .create(&name, &r.binding.target, v.expose())
            .map_err(|_| Failure::Uncertain)
    }
    fn discard(&self, r: &Reference) -> Result<()> {
        let name = self.name(r)?;
        #[cfg(target_os = "linux")]
        if self.backend == Backend::Platform {
            return self
                .secret_service("discard", &name, &r.binding.target, None)
                .map(drop);
        }
        self.read(r)?;
        if !self
            .keys()?
            .remove(&name)
            .map_err(|_| Failure::Unavailable)?
        {
            return Err(Failure::Changed);
        }
        Ok(())
    }
}
#[cfg(target_os = "linux")]
impl SystemStore {
    fn secret_service(
        &self,
        op: &str,
        name: &str,
        target: &str,
        value: Option<&Secret>,
    ) -> Result<Secret> {
        use std::{
            io::{Read, Write},
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        use zeroize::Zeroizing;
        let address = std::env::var_os("DBUS_SESSION_BUS_ADDRESS")
            .filter(|a| !a.is_empty())
            .ok_or(Failure::NoSession)?;
        use std::os::unix::process::CommandExt;
        let mut command = Command::new("/usr/bin/python3");
        // SAFETY: no allocation or lock in the child before exec.
        unsafe {
            command.pre_exec(|| {
                if libc::syscall(
                    libc::SYS_close_range,
                    3u32,
                    u32::MAX,
                    libc::CLOSE_RANGE_CLOEXEC,
                ) < 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command
            .args(["-I", "-B", "-c", include_str!("service.py")])
            .env_clear()
            .env("DBUS_SESSION_BUS_ADDRESS", address)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Failure::Unavailable)?;
        let mut input = child.stdin.take().ok_or(Failure::Unavailable)?;
        let request = Zeroizing::new(
            serde_json::to_vec(&(op, &self.group, name, target, value.map(Secret::expose)))
                .map_err(|_| Failure::Invalid)?,
        );
        let sent = input.write_all(&request);
        drop(input);
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => match status.code() {
                    Some(0) if sent.is_ok() => break,
                    Some(2) => return Err(Failure::Locked),
                    Some(3) => return Err(Failure::Missing),
                    Some(4) => return Err(Failure::Changed),
                    Some(5) => return Err(Failure::Denied),
                    _ => return Err(Failure::Unavailable),
                },
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Failure::Uncertain);
                }
            }
        }
        let mut s = Zeroizing::new(String::new());
        child
            .stdout
            .take()
            .ok_or(Failure::Unavailable)?
            .take(crate::MAX_KEY as u64 + 1)
            .read_to_string(&mut s)
            .map_err(|_| Failure::Invalid)?;
        if op == "read" {
            crate::content(&s).map_err(|_| Failure::Invalid)?;
        }
        Ok(Secret::new(std::mem::take(&mut *s)))
    }
}
