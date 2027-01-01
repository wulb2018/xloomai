use super::*;
use crate::graphics::{Adapter, Draw, Event, Frame, Graphics, Shader, Size, Surface, Texture};
use endpoint::{closed, denied};
use std::collections::VecDeque;

impl Runtime {
    pub fn allow_graphics(
        &self,
        strand: &str,
        key: &str,
        policy: Graphics,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot open graphics surfaces".into());
        }
        self.install_allowed(strand, key, What::Graphics(Arc::new(policy)), false, wait)
    }
}
fn n(i: &mut Input<'_>) -> ResultIo<i64> {
    i.i64().ok_or_else(bad)
}
fn index(i: &mut Input<'_>) -> ResultIo<usize> {
    n(i)?.try_into().map_err(|_| bad())
}
fn color(i: &mut Input<'_>) -> ResultIo<[u8; 4]> {
    Ok(u32::try_from(n(i)?).map_err(|_| bad())?.to_be_bytes())
}
fn wait(i: &mut Input<'_>) -> ResultIo<Duration> {
    Ok(Duration::from_millis(index(i)? as u64))
}
fn size(i: &mut Input<'_>) -> ResultIo<Size> {
    let mut b = section(i)?;
    let mut axis = || u32::try_from(n(&mut b)?).map_err(|_| bad());
    Ok(Size {
        width: axis()?,
        height: axis()?,
        scale: axis()?,
    })
}
fn put_size(o: &mut Output, s: Size) {
    o.record(|o| {
        o.i64(s.width.into())
            .i64(s.height.into())
            .i64(s.scale.into());
    });
}
fn limit() -> io::Error {
    io::Error::other(gui::PlatformError("budget_exceeded"))
}
fn frame(
    i: &mut Input<'_>,
    adapter: Adapter,
    current: Size,
    expected: i64,
    driver: &dyn Surface,
) -> ResultIo<Frame> {
    let mut f = section(i)?;
    let number = n(&mut f)?;
    let size = size(&mut f)?;
    if number != expected || size != current {
        return Err(bad());
    }
    let clear = color(&mut f)?;
    let count = f
        .count()
        .filter(|v| *v <= 65536 && *v <= adapter.upload_bytes / 24)
        .ok_or_else(limit)?;
    let mut vertices = Vec::with_capacity(count * 24);
    for _ in 0..count {
        let mut v = section(&mut f)?;
        for j in 0..5 {
            let x = f64::from_bits(n(&mut v)? as u64);
            let range = if j == 2 {
                0.0..=1.0
            } else {
                -65536.0..=65536.0
            };
            if !range.contains(&x) {
                return Err(bad());
            }
            vertices.extend((x as f32).to_le_bytes());
        }
        vertices.extend(color(&mut v)?);
    }
    let texture = match byte(&mut f)? {
        0 => None,
        1 => {
            let mut t = section(&mut f)?;
            let mut ext = section(&mut t)?;
            let width = index(&mut ext)?;
            let height = index(&mut ext)?;
            let stride = index(&mut t)?;
            if width == 0
                || height == 0
                || width > 16777216 / height
                || stride < width * 4
                || stride > (adapter.upload_bytes - vertices.len()) / height
                || t.count() != Some(stride * height)
            {
                return Err(limit());
            }
            let rgba = t.take(stride * height).ok_or_else(bad)?.to_vec();
            Some(Texture {
                width,
                height,
                stride,
                rgba,
            })
        }
        _ => return Err(bad()),
    };
    let batches = f.count().filter(|v| *v <= 1024).ok_or_else(limit)?;
    let mut draws = Vec::with_capacity(batches);
    let mut previous = 0;
    let mut remaining = 262144;
    for _ in 0..batches {
        let mut d = section(&mut f)?;
        let layer = n(&mut d)?;
        let mut pipe = section(&mut d)?;
        let (tag, mut payload) = case(&mut pipe)?;
        let shader = match tag {
            0 => Shader::Color,
            1 if texture.is_some() => Shader::Textured,
            2 => {
                let asset = n(&mut payload)?;
                if asset <= 0 || !driver.allows(asset) {
                    return Err(denied());
                }
                Shader::Installed(asset)
            }
            _ => return Err(bad()),
        };
        let depth = byte(&mut pipe)? != 0;
        let blend = byte(&mut pipe)? != 0;
        let first = index(&mut d)?;
        let len = index(&mut d)?;
        if layer < previous
            || first > count
            || len == 0
            || len > count - first
            || len > remaining
            || !len.is_multiple_of(3)
        {
            return Err(bad());
        }
        previous = layer;
        remaining -= len;
        draws.push(Draw {
            layer,
            shader,
            depth,
            blend,
            first,
            count: len,
        });
    }
    Ok(Frame {
        number,
        size,
        clear,
        vertices,
        texture,
        draws,
    })
}

pub(in crate::runtime::v5::allowed::readers) struct Session {
    driver: Box<dyn Surface>,
    frames: VecDeque<Frame>,
    _slot: tokio::sync::OwnedSemaphorePermit,
    info: Adapter,
    size: Size,
    sequence: i64,
    issued: i64,
    completed: i64,
    minimized: bool,
    lost: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.driver.drain();
    }
}
impl Session {
    pub(super) fn open(g: &Graphics, data: &[u8], stop: &dyn Fn() -> bool) -> ResultIo<Box<Self>> {
        let mut req = section(&mut Input::new(data))?;
        let title = req
            .string()
            .filter(|t| t.len() <= 1024 && !t.contains('\0'))
            .ok_or_else(bad)?;
        let size = size(&mut req)?;
        size.physical(g.info)?;
        let slot = g.reserve()?;
        let driver = g.factory.open(&title, size, stop)?;
        Ok(Box::new(Self {
            driver,
            frames: VecDeque::with_capacity(2),
            _slot: slot,
            info: g.info,
            size,
            sequence: 0,
            issued: 0,
            completed: 0,
            minimized: false,
            lost: false,
        }))
    }
    fn event(&mut self, event: Event, o: &mut Output) -> ResultIo<()> {
        self.sequence = self.sequence.checked_add(1).ok_or_else(bad)?;
        match &event {
            Event::Resized(s) | Event::Restored(s) => {
                s.physical(self.info)?;
                self.size = *s;
                if matches!(event, Event::Restored(_)) {
                    self.minimized = false;
                }
            }
            Event::Key(name, _) if name.len() > 256 => return Err(bad()),
            Event::Minimized => self.minimized = true,
            Event::Closed | Event::DeviceLost => self.lost = true,
            _ => (),
        }
        o.0.push(1);
        o.record(|o| {
            o.i64(self.sequence as u64);
            match event {
                Event::Resized(s) => o.u32(0).record(|o| put_size(o, s)),
                Event::Key(name, down) => o.u32(1).record(|o| {
                    o.string(&name).0.push(down.into());
                }),
                Event::Minimized => system::choice(o, 2),
                Event::Restored(s) => o.u32(3).record(|o| put_size(o, s)),
                Event::DeviceLost => system::choice(o, 4),
                Event::Closed => system::choice(o, 5),
            }
        });
        Ok(())
    }
    pub(super) fn operate(
        &mut self,
        member: usize,
        data: &[u8],
        stop: &dyn Fn() -> bool,
    ) -> ResultIo<(Vec<u8>, Option<u64>)> {
        if self.lost || stop() {
            return Err(closed());
        }
        let mut i = Input::new(data);
        let mut out = Output(vec![0]);
        match member {
            1 => out.record(|o| {
                system::choice(o, self.info.backend as u32);
                o.i64(self.info.upload_bytes as u64)
                    .i64(self.info.max_pixels as u64);
                o.0.push(self.info.compute.into());
            }),
            2 => {
                let timeout = wait(&mut i)?;
                match self.driver.next(timeout, stop) {
                    Ok(Some(event)) => self
                        .event(event, &mut out)
                        .inspect_err(|_| self.lost = true)?,
                    Ok(None) => out.0.push(0),
                    Err(e) => {
                        self.lost = true;
                        return Err(e);
                    }
                }
            }
            3 => {
                if self.minimized || self.frames.len() >= 2 {
                    return Err(io::ErrorKind::ResourceBusy.into());
                }
                let seq = self.issued.checked_add(1).ok_or_else(bad)?;
                let upload = frame(&mut i, self.info, self.size, seq, &*self.driver)?;
                if stop() {
                    return Err(closed());
                }
                self.frames.push_back(upload);
                self.driver
                    .present(self.frames.back().unwrap(), stop)
                    .inspect_err(|_| self.lost = true)?;
                self.issued = seq;
            }
            4 => {
                let seq = n(&mut i)?;
                if seq <= self.completed || seq > self.issued {
                    return Err(bad());
                }
                let ready = self
                    .driver
                    .fence(seq, wait(&mut i)?, stop)
                    .inspect_err(|_| self.lost = true)?;
                if ready {
                    self.completed = seq;
                    while self.frames.front().is_some_and(|frame| frame.number <= seq) {
                        self.frames.pop_front();
                    }
                }
                out.0.push(ready.into());
            }
            _ => return Err(bad()),
        }
        Ok((out.0, None))
    }
}
