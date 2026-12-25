//! Owner-thread export table for trusted, closed, value-only X images.
//! The host fixes the image and signatures. No file names come from C.
use crate::{Response, Tools};
use serde_json::Value;
use std::{
    collections::BTreeMap, marker::PhantomData, path::Path, rc::Rc, sync::Mutex, time::Duration,
};
use x_runtime::{Runtime, StrandId};

#[repr(i32)]
#[derive(Debug, Clone, Copy)]
pub enum Error {
    Null = 1,
    Handle,
    Tool,
    Signature,
    Runtime,
    Cleanup,
    Source,
}

pub struct Contract<'a> {
    /// Immutable installation under host control, including the sidecar.
    pub image: &'a Path,
    pub approved: &'a [u8],
    pub strand: &'a str,
    pub version: u32,
    pub tools: &'a [(&'a str, &'a str)],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Counts {
    pub live: u64,
    pub woven: u64,
    pub rejected: u64,
    pub calls: u64,
    pub cleaned: u64,
}

struct Instance {
    rt: Runtime,
    id: StrandId,
}

#[derive(Default)]
pub struct Exports {
    instances: BTreeMap<u64, Instance>,
    counts: Counts,
    owner: PhantomData<Rc<()>>,
}

impl Exports {
    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn create(&mut self, c: Contract<'_>) -> Result<u64, Error> {
        static NEXT: Mutex<u64> = Mutex::new(1);
        if !c.image.is_absolute()
            || !c.image.symlink_metadata().is_ok_and(|m| m.is_file())
            || std::fs::read(c.image).map_err(|_| Error::Source)? != c.approved
        {
            return Err(Error::Source);
        }
        let handle = {
            let mut next = NEXT.lock().map_err(|_| Error::Handle)?;
            let handle = *next;
            *next = handle.checked_add(1).ok_or(Error::Handle)?;
            handle
        };
        let rt = Runtime::new().map_err(|_| Error::Runtime)?;
        let id = rt.weave(c.image).map_err(|_| Error::Runtime)?;
        self.counts.woven += 1;
        let verified = rt.image_info(id).is_some_and(|img| {
            img.strand == c.strand
                && img.version == c.version
                && img.abi_version == 6
                && img.previews.is_empty()
                && rt.ports(id).is_empty()
                && img.nets.is_empty()
                && img.keys.is_empty()
                && img.listens.is_empty()
                && img.sources.is_empty()
                && rt.resource_snapshot() == Default::default()
                && img.tools.len() == c.tools.len()
                && img
                    .tools
                    .iter()
                    .all(|(name, sig)| c.tools.contains(&(name.as_str(), sig.as_str())))
                && Tools::bind(&rt, id).is_ok()
        });
        let instance = Instance { rt, id };
        if !verified {
            self.counts.rejected += 1;
            self.retire(instance)?;
            return Err(Error::Signature);
        }
        self.instances.insert(handle, instance);
        self.counts.live += 1;
        Ok(handle)
    }

    pub fn call(&mut self, handle: u64, tool: &str, args: &str) -> Result<Value, Error> {
        let Instance { rt, id } = self.instances.get(&handle).ok_or(Error::Handle)?;
        let tools = Tools::bind(rt, *id).map_err(|_| Error::Runtime)?;
        if !tools.tools.contains_key(tool) {
            return Err(Error::Tool);
        }
        self.counts.calls += 1;
        match tools
            .call_within(tool, args, None, Some(Duration::from_secs(3)))
            .map_err(|_| Error::Runtime)?
        {
            Response::Value(v) => Ok(v),
            Response::Draft(_) => Err(Error::Runtime),
        }
    }

    pub fn release(&mut self, handle: u64) -> Result<(), Error> {
        let instance = self.instances.remove(&handle).ok_or(Error::Handle)?;
        self.counts.live -= 1;
        self.retire(instance)
    }

    fn retire(&mut self, Instance { rt, id }: Instance) -> Result<(), Error> {
        rt.unweave(id);
        let clean = rt.strand_count() == 0
            && rt.live_region_bytes() == 0
            && !rt.has_pending()
            && rt.resource_snapshot() == Default::default();
        let shadow = rt.shadow_dir().to_owned();
        drop(rt);
        if !clean || shadow.try_exists().map_err(|_| Error::Cleanup)? {
            return Err(Error::Cleanup);
        }
        self.counts.cleaned += 1;
        Ok(())
    }
}
