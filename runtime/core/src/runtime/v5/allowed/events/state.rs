//! 一个授权对应一个状态机。只有所属线程访问。时间在处理每个请求前采样一次。
use super::*;
use std::collections::{BTreeMap, VecDeque};
use x_files::{RawCode, Retry, Source};

pub(super) enum Request {
    Now,
    Channel(i64),
    Send(i64, Option<Vec<u8>>),
    Close(i64),
    Release(i64),
    Group,
    Select(i64, Vec<i64>, i64),
    Take(i64),
    Cancel(i64),
    Stop(i64),
    Finish(i64),
}

impl Request {
    pub(super) fn decode(member: usize, slot: &Slot, mem: Vec<u8>) -> Result<Self, String> {
        let word = |i, at| {
            slot.word(&mem, i, at)
                .map(|x| x as i64)
                .ok_or("the event argument slots are not complete")
        };
        let codec = &Contract::Events.abi().1;
        // 超限时只看槽，保留未知编号和已关闭的拒绝优先级。
        Ok(match member {
            0 => Self::Now,
            1 => Self::Channel(word(0, 0)?),
            2 => {
                let id = word(0, 0)?;
                let data = if (0..=4096).contains(&word(1, 8)?) {
                    let data = codec.encode(slot, mem)?;
                    Some(
                        Input::new(&data[8..])
                            .bytes()
                            .ok_or("invalid message encoding")?,
                    )
                } else {
                    None
                };
                Self::Send(id, data)
            }
            3 => Self::Close(word(0, 0)?),
            4 => Self::Release(word(0, 0)?),
            5 => Self::Group,
            6 => {
                let owner = word(0, 0)?;
                let deadline = word(2, 0)?;
                let mut sources = Vec::new();
                // List 槽是表头指针，不能把紧邻的 deadline 当成长度。
                let head = word(1, 0)? as usize;
                if head != 0 {
                    let header = guard::copy_in(head, 24).ok_or("invalid source list")?;
                    let mut h = Input::new(&header);
                    let ptr = h.i64().ok_or("invalid source address")? as usize;
                    let n = h.i64().ok_or("invalid number of sources")? as usize;
                    if n > h.i64().ok_or("invalid source capacity")? as usize {
                        return Err("more sources than the capacity".into());
                    }
                    if (1..=16).contains(&n) {
                        let ids = guard::copy_in(ptr, 8 * n).ok_or("invalid source number")?;
                        let mut ids = Input::new(&ids);
                        for _ in 0..n {
                            sources.push(ids.i64().ok_or("missing source number")?)
                        }
                    }
                }
                Self::Select(owner, sources, deadline)
            }
            7 => Self::Take(word(0, 0)?),
            8 => Self::Cancel(word(0, 0)?),
            9 => Self::Stop(word(0, 0)?),
            10 => Self::Finish(word(0, 0)?),
            _ => return Err("unknown event operation".into()),
        })
    }
}

struct Channel {
    capacity: usize,
    items: VecDeque<Vec<u8>>,
    closed: bool,
}
#[derive(Default)]
struct Group {
    cursor: usize,
    stopped: bool,
}
struct Job {
    owner: i64,
    sources: Vec<i64>,
    deadline: i64,
    end: Option<End>,
}
enum End {
    Message(i64, Vec<u8>),
    Drained(i64),
    Expired,
    Cancelled,
}

impl End {
    fn write(out: &mut Output, end: &Self) {
        match end {
            Self::Message(id, data) => out.u32(0).record(|o| {
                o.i64(*id as u64).bytes(data);
            }),
            Self::Drained(id) => out.u32(1).record(|o| {
                o.i64(*id as u64);
            }),
            Self::Expired => system::choice(out, 2),
            Self::Cancelled => system::choice(out, 3),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    serial: i64,
    channels: BTreeMap<i64, Channel>,
    groups: BTreeMap<i64, Group>,
    jobs: BTreeMap<i64, Job>,
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum Error {
    Busy = 5,
    TooLarge = 6,
    Length = 7,
    Position = 8,
    Capacity = 9,
    Invalid = 10,
    WouldBlock = 13,
    Closed = 14,
}
use Error::*;

impl State {
    fn allocate(&mut self) -> Result<i64, Error> {
        self.serial = self.serial.checked_add(1).ok_or(TooLarge)?;
        Ok(self.serial)
    }

    pub(super) fn next(&self) -> Option<i64> {
        self.jobs
            .values()
            .filter(|j| j.end.is_none())
            .map(|j| j.deadline)
            .min()
    }

    // BTreeMap 按不复用的编号顺序扫描。只合并通知，不合并消息或终态。
    pub(super) fn settle(&mut self, now: i64, wake: &EventWake) {
        let mut changed = false;
        for job in self.jobs.values_mut().filter(|j| j.end.is_none()) {
            if job.deadline <= now {
                job.end = Some(End::Expired);
                changed = true;
                continue;
            }
            let group = self.groups.get_mut(&job.owner).unwrap();
            let n = job.sources.len();
            for offset in 0..n {
                let index = (group.cursor + offset) % n;
                let id = job.sources[index];
                let channel = self.channels.get_mut(&id).unwrap();
                job.end = Some(if let Some(data) = channel.items.pop_front() {
                    End::Message(id, data)
                } else if channel.closed {
                    End::Drained(id)
                } else {
                    continue;
                });
                group.cursor = (index + 1) % n;
                changed = true;
                break;
            }
        }
        if changed {
            wake.signal(false);
        }
    }

    pub(super) fn execute(&mut self, req: Request, now: i64, wake: &EventWake) -> Vec<u8> {
        use Request::*;
        let operation = match &req {
            Now => return now.to_le_bytes().to_vec(),
            Channel(_) => "events.channel",
            Send(..) => "events.send",
            Close(_) => "events.close",
            Release(_) => "events.release",
            Group => "events.group",
            Select(..) => "events.select",
            Take(_) => "events.take",
            Cancel(_) => "events.cancel",
            Stop(_) => "events.stop",
            Finish(_) => "events.finish",
        };
        let mut out = Output(vec![0]);
        if let Err(e) = self.apply(req, now, wake, &mut out) {
            out = Output(vec![1]);
            system::SystemError {
                operation,
                source: Source::Library,
                raw: RawCode::Absent,
                bytes: None,
                outcome_known: true,
                retry: if matches!(e, Busy | WouldBlock) {
                    Retry::WhenReady
                } else {
                    Retry::No
                },
            }
            .write(&mut out, |o| system::choice(o, e as u32));
        }
        out.0
    }

    fn apply(
        &mut self,
        req: Request,
        now: i64,
        wake: &EventWake,
        out: &mut Output,
    ) -> Result<(), Error> {
        match req {
            Request::Now => unreachable!(),
            Request::Channel(capacity) => {
                if !(1..=64).contains(&capacity) {
                    return Err(Capacity);
                }
                if self.channels.len() >= 16 {
                    return Err(Busy);
                }
                let id = self.allocate()?;
                self.channels.insert(
                    id,
                    Channel {
                        capacity: capacity as usize,
                        items: VecDeque::new(),
                        closed: false,
                    },
                );
                out.i64(id as u64);
            }
            Request::Send(id, data) => {
                let c = self.channels.get_mut(&id).ok_or(Invalid)?;
                if c.closed {
                    return Err(Closed);
                }
                let data = data.ok_or(TooLarge)?;
                if c.items.len() == c.capacity {
                    return Err(WouldBlock);
                }
                c.items.push_back(data);
                self.settle(now, wake);
            }
            Request::Close(id) => {
                self.channels.get_mut(&id).ok_or(Invalid)?.closed = true;
                self.settle(now, wake);
            }
            Request::Release(id) => {
                let c = self.channels.get(&id).ok_or(Invalid)?;
                if !c.closed || !c.items.is_empty() {
                    return Err(Busy);
                }
                self.channels.remove(&id);
            }
            Request::Group => {
                if self.groups.len() >= 16 {
                    return Err(Busy);
                }
                let id = self.allocate()?;
                self.groups.insert(id, Group::default());
                out.i64(id as u64);
            }
            Request::Select(owner, sources, deadline) => {
                if self.groups.get(&owner).ok_or(Invalid)?.stopped {
                    return Err(Closed);
                }
                if deadline < 0 {
                    return Err(Position);
                }
                if !(1..=16).contains(&sources.len()) {
                    return Err(Length);
                }
                for (i, id) in sources.iter().enumerate() {
                    if !self.channels.contains_key(id) || sources[..i].contains(id) {
                        return Err(Invalid);
                    }
                }
                if self.jobs.len() >= 64 {
                    return Err(Busy);
                }
                let id = self.allocate()?;
                self.jobs.insert(
                    id,
                    Job {
                        owner,
                        sources,
                        deadline,
                        end: None,
                    },
                );
                self.settle(now, wake);
                out.i64(id as u64);
            }
            Request::Take(id) => {
                if self.jobs.get(&id).ok_or(Invalid)?.end.is_some() {
                    out.option(&self.jobs.remove(&id).unwrap().end, End::write);
                } else {
                    out.0.push(0)
                }
            }
            Request::Cancel(id) => {
                let job = self.jobs.get_mut(&id).ok_or(Invalid)?;
                out.0.push(job.end.is_none().into());
                if job.end.is_none() {
                    job.end = Some(End::Cancelled);
                    wake.signal(false)
                }
            }
            Request::Stop(owner) => {
                self.groups.get_mut(&owner).ok_or(Invalid)?.stopped = true;
                let mut n = 0;
                for j in self
                    .jobs
                    .values_mut()
                    .filter(|j| j.owner == owner && j.end.is_none())
                {
                    j.end = Some(End::Cancelled);
                    n += 1;
                }
                if n > 0 {
                    wake.signal(false)
                }
                out.i64(n);
            }
            Request::Finish(owner) => {
                if self.jobs.values().any(|j| j.owner == owner) {
                    return Err(Busy);
                }
                self.groups.remove(&owner).ok_or(Invalid)?;
            }
        }
        Ok(())
    }
}
