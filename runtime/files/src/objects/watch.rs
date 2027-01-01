//! Continuous single-directory observation. A loss stays sticky until the
//! caller actually receives a fresh snapshot.
use super::*;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub enum Hint {
    Changed(u64, u64),
    Overflow,
    Invalidated,
    Cancelled,
    Timeout,
}
pub struct Listing {
    pub identity: (u64, Vec<u8>),
    pub epoch: Vec<u8>,
    pub sequence: u64,
    pub entries: Vec<(OsString, Info)>,
    pub complete: bool,
}
pub struct Watch {
    source: os::Events,
    dir: File,
    path: Names,
    identity: (u64, Vec<u8>),
    epoch: Vec<u8>,
    start: Instant,
    sequence: u64,
    pending: VecDeque<(u64, u64)>,
    capacity: usize,
    lost: bool,
    invalid: bool,
}
pub(super) enum Batch {
    Empty,
    Count(usize),
    Lost,
    Invalid,
}
impl Root {
    pub fn watch(&self, path: Names, capacity: usize) -> Result<Watch> {
        if !(1..=4096).contains(&capacity) {
            return Err(invalid());
        }
        let dir = self.walk(&path)?;
        let identity = os::identity(&dir)?;
        let source = os::Events::new(&dir)?;
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        let mut epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_le_bytes()
            .to_vec();
        epoch.extend(std::process::id().to_le_bytes());
        epoch.extend(SERIAL.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        Ok(Watch {
            source,
            dir,
            path,
            identity,
            epoch,
            start: Instant::now(),
            sequence: 0,
            pending: VecDeque::new(),
            capacity,
            lost: false,
            invalid: false,
        })
    }
}
impl Watch {
    pub fn now(&self) -> u64 {
        self.start.elapsed().as_millis().min(i64::MAX as u128) as u64
    }
    fn verify(&mut self, root: &Root) -> Result<()> {
        if self.invalid {
            return Err(deny());
        }
        let result = (|| {
            let path = root.origin.as_ref().ok_or_else(deny)?;
            if os::identity(&os::root(path, None)?)? != os::identity(&root.file)?
                || os::identity(&root.walk(&self.path)?)? != self.identity
            {
                return Err(deny());
            }
            Ok(())
        })();
        self.invalid = result.is_err();
        result
    }
    fn pump(&mut self) -> Result<()> {
        for _ in 0..16 {
            match self.source.poll().inspect_err(|_| self.invalid = true)? {
                Batch::Empty => return Ok(()),
                Batch::Invalid => {
                    self.invalid = true;
                    return Err(deny());
                }
                Batch::Lost => self.lost = true,
                Batch::Count(n) => {
                    let tick = self.now();
                    if n > self.capacity - self.pending.len() {
                        self.lost = true
                    }
                    if !self.lost {
                        for _ in 0..n {
                            self.sequence = self
                                .sequence
                                .checked_add(1)
                                .filter(|&n| n <= i64::MAX as u64)
                                .ok_or_else(invalid)?;
                            self.pending.push_back((self.sequence, tick));
                        }
                    }
                }
            }
        }
        self.lost = true;
        Ok(())
    }
    pub fn snapshot(&mut self, root: &Root) -> Result<Listing> {
        self.verify(root)?;
        self.pump()?;
        let sequence = self.sequence;
        // Start another interval before enumerating. Do not consume subsequent
        // hints. Until delivery the previous snapshot cannot be relied upon.
        self.pending.clear();
        self.lost = false;
        let result = (|| {
            let entries = root.visible(&self.path, Root::list_dir(&self.dir)?);
            self.pump()?;
            self.verify(root)?;
            Ok(Listing {
                identity: self.identity.clone(),
                epoch: self.epoch.clone(),
                sequence,
                entries,
                complete: !self.lost,
            })
        })();
        self.lost = true;
        result
    }
    pub fn next(&mut self, root: &Root, ms: u64, stop: impl Fn() -> bool) -> Result<Hint> {
        if ms > 30000 {
            return Err(invalid());
        }
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            if stop() {
                return Ok(Hint::Cancelled);
            }
            if self.verify(root).is_err() {
                return Ok(Hint::Invalidated);
            }
            self.pump()?;
            if self.lost {
                return Ok(Hint::Overflow);
            }
            if let Some(&(n, t)) = self.pending.front() {
                return Ok(Hint::Changed(n, t));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Hint::Timeout);
            }
            std::thread::sleep(left.min(Duration::from_millis(10)))
        }
    }
    pub fn accept(&mut self, sequence: u64) {
        if sequence == 0 {
            self.lost = false
        } else if self.pending.front().is_some_and(|&(n, _)| n == sequence) {
            self.pending.pop_front();
        }
    }
}
