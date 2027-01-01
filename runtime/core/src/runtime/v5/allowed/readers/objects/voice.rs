//! Direction, recognition provider and desktop privileges are independent.
use super::*;
use endpoint::{closed, denied};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use x_mic::pcm;
const LIMIT: usize = 4 * 1024 * 1024;
pub struct Audio {
    pub catalog: Arc<pcm::Catalog>,
    pub record: bool,
    pub play: bool,
}
pub trait Recognizer: Send + Sync {
    /// Local-only provider. Observe cancellation and discard intermediate buffers.
    fn recognize(&self, rate: u32, samples: &[i16], stopped: &dyn Fn() -> bool)
        -> ResultIo<String>;
}
pub struct SpeechService(String);
impl SpeechService {
    pub fn https(endpoint: &str) -> ResultIo<Self> {
        let url = url::Url::parse(endpoint).map_err(|_| bad())?;
        if url.scheme() != "https"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(bad());
        }
        Ok(Self(url.to_string()))
    }
}
#[derive(Default)]
pub struct Speech {
    pub devices: Option<Arc<pcm::Catalog>>,
    pub local_system: bool,
    pub offline: BTreeMap<String, Arc<dyn Recognizer>>,
    pub remote: BTreeMap<String, SpeechService>,
}
pub(in crate::runtime::v5::allowed::readers) struct Channel {
    stream: Box<dyn pcm::Stream>,
    catalog: Arc<pcm::Catalog>,
    epoch: i64,
    record: bool,
    volume: i64,
    pending: Option<Vec<i16>>,
}
fn samples<'a>(i: &mut Input<'a>) -> ResultIo<&'a [u8]> {
    let len = i.count().ok_or_else(bad)?;
    if len == 0 || len > LIMIT || len % 2 != 0 {
        return Err(bad());
    }
    i.take(len).ok_or_else(bad)
}
fn scale(x: i16, volume: i64) -> i16 {
    (i64::from(x) * volume / 100) as i16
}
fn decode(bytes: &[u8], volume: i64) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| scale(i16::from_le_bytes(*b), volume))
        .collect()
}
fn error(op: &'static str, e: io::Error) -> Reply {
    Reply::Done(problem(op, e, None, None))
}
fn flag(i: &mut Input<'_>) -> ResultIo<bool> {
    Ok(byte(i)? != 0)
}
fn rate(i: &mut Input<'_>) -> ResultIo<u32> {
    i.i64()
        .filter(|n| (8000..=192000).contains(n))
        .map(|n| n as u32)
        .ok_or_else(bad)
}
impl Channel {
    pub(super) fn open(policy: &Audio, data: &[u8]) -> ResultIo<Self> {
        let mut i = Input::new(data);
        let mut d = section(&mut i)?;
        let info = pcm::Info {
            id: d.bytes().ok_or_else(bad)?,
            epoch: d.i64().ok_or_else(bad)?,
            label: d.string().ok_or_else(bad)?,
            default: flag(&mut d)?,
            input: flag(&mut d)?,
            output: flag(&mut d)?,
        };
        let record = flag(&mut i)?;
        if !(if record { policy.record } else { policy.play }) {
            return Err(denied());
        }
        let mut fmt = section(&mut i)?;
        let hz = rate(&mut fmt)?;
        let volume = fmt
            .i64()
            .filter(|v| (0..=100).contains(v))
            .ok_or_else(bad)?;
        Ok(Self {
            stream: policy.catalog.open(&info, record, hz)?,
            catalog: policy.catalog.clone(),
            epoch: info.epoch,
            record,
            volume,
            pending: None,
        })
    }
    pub(in crate::runtime::v5::allowed::readers) fn accept(&mut self) -> bool {
        self.pending = None;
        self.catalog.current(self.epoch)
    }
    pub(super) fn operate(
        &mut self,
        member: usize,
        data: &[u8],
        stopped: &dyn Fn() -> bool,
    ) -> ResultIo<(Vec<u8>, Option<u64>)> {
        let mut i = Input::new(data);
        let mut out = Output(vec![0]);
        if self.record != (member == 1) {
            return Err(denied());
        }
        if stopped() {
            return Err(closed());
        }
        if !self.record {
            let pcm = decode(samples(&mut i)?, self.volume);
            if !self.catalog.current(self.epoch) || stopped() {
                return Err(closed());
            }
            let frames = self.stream.play(&pcm)?;
            if frames > pcm.len() {
                return Err(bad());
            }
            out.i64(frames as u64);
            return Ok((out.0, None));
        }
        let ms = number(&mut i)?;
        let end = Instant::now()
            .checked_add(Duration::from_millis(ms))
            .ok_or_else(bad)?;
        loop {
            if stopped() {
                return Err(closed());
            }
            if !self.catalog.current(self.epoch) {
                system::choice(&mut out, 2);
                break;
            }
            if self.pending.is_none() {
                self.pending = match self.stream.capture() {
                    Ok(v) => v,
                    Err(e) if e.kind() == io::ErrorKind::NotConnected => {
                        system::choice(&mut out, 2);
                        break;
                    }
                    Err(e) => return Err(e),
                };
            }
            if let Some(v) = &self.pending {
                if v.is_empty() || v.len() > LIMIT / 2 {
                    return Err(bad());
                }
                if !self.catalog.current(self.epoch) {
                    system::choice(&mut out, 2);
                    break;
                }
                let mut pcm = Vec::with_capacity(v.len() * 2);
                let mut energy = 0u64;
                for x in v {
                    let sample = scale(*x, self.volume);
                    pcm.extend(sample.to_le_bytes());
                    energy += i64::from(sample).pow(2) as u64;
                }
                let active = energy >= v.len() as u64 * 512 * 512;
                out.u32(0).record(|o| {
                    o.bytes(&pcm).0.push(active.into());
                });
                return Ok((out.0, Some(0)));
            }
            if Instant::now() >= end {
                system::choice(&mut out, 1);
                break;
            }
            std::thread::sleep(
                Duration::from_millis(3).min(end.saturating_duration_since(Instant::now())),
            );
        }
        Ok((out.0, None))
    }
}
impl Runtime {
    pub fn allow_audio(
        &self,
        strand: &str,
        key: &str,
        policy: Audio,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant audio".into());
        }
        self.install_allowed(strand, key, What::Audio(Arc::new(policy)), false, wait)
    }
    pub fn allow_speech(
        &self,
        strand: &str,
        key: &str,
        policy: Speech,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual()
            || policy.offline.keys().chain(policy.remote.keys()).any(|k| {
                k.is_empty()
                    || k.len() > 128
                    || !k
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        {
            return Err("offline, or the name of the recognition service is invalid".into());
        }
        self.install_allowed(strand, key, What::Speech(Arc::new(policy)), false, wait)
    }
}
enum Choice {
    System,
    Offline(String),
    Remote(String),
}
fn request(data: &[u8]) -> ResultIo<(Choice, u32, Vec<u8>)> {
    let mut i = Input::new(data);
    let (kind, mut detail) = case(&mut i)?;
    let which = match kind {
        0 => Choice::System,
        1 => Choice::Offline(detail.string().ok_or_else(bad)?),
        2 => Choice::Remote(detail.string().ok_or_else(bad)?),
        _ => return Err(bad()),
    };
    let hz = rate(&mut i)?;
    let bytes = samples(&mut i)?;
    if bytes.iter().all(|x| *x == 0) {
        return Err(bad());
    }
    Ok((which, hz, bytes.to_vec()))
}
impl Call<'_> {
    async fn recognize_voice(
        &mut self,
        policy: &Speech,
        data: &[u8],
        turn: Turn,
    ) -> ResultIo<Option<(Turn, String)>> {
        let (path, hz, bytes) = request(data)?;
        let stop = turn.stop.clone();
        let engine = match path {
            Choice::Remote(name) => {
                let service = policy.remote.get(&name).ok_or_else(denied)?;
                let text = self
                    .voice_upload(service.0.clone(), i64::from(hz), bytes, &stop)
                    .await?;
                return Ok(Some((turn, text)));
            }
            Choice::Offline(name) => Some(policy.offline.get(&name).ok_or_else(denied)?.clone()),
            Choice::System if policy.local_system && hz == 16000 => None,
            Choice::System => {
                return Err(if policy.local_system {
                    io::ErrorKind::Unsupported.into()
                } else {
                    denied()
                })
            }
        };
        // 取消只结束等待。即使引擎不响应，旧代也要占用名额直到工作线程退出。
        let work = net::io().spawn_blocking(move || {
            if turn.stop.stopped() {
                return Err(closed());
            }
            let pcm = decode(&bytes, 100);
            let text = if let Some(engine) = engine {
                engine.recognize(hz, &pcm, &|| turn.stop.stopped())?
            } else {
                x_mic::transcribe_pcm(&pcm).map_err(|_| io::ErrorKind::Unsupported)?
            };
            Ok((turn, text))
        });
        let Some(done) = stop.until(work).await else {
            return Ok(None);
        };
        done.map_err(io::Error::other)?.map(Some)
    }
    pub(in crate::runtime::v5::allowed) async fn speech(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Speech(policy) = &site.what else {
            return Err("invalid recognition grant".into());
        };
        let data = Contract::Speech.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let mut out = Output(vec![0]);
        let turn = if member == 0 {
            let Some(catalog) = &policy.devices else {
                return Ok(error("speech.devices", denied()));
            };
            out.list(&catalog.devices(), |o, d| {
                o.bytes(&d.id).i64(d.epoch as u64).string(&d.label);
                o.0.extend([d.default as u8, d.input as u8, d.output as u8]);
            });
            turn
        } else {
            let stop = turn.stop.clone();
            match self.recognize_voice(policy, &data, turn).await {
                _ if stop.stopped() || self.interrupted() => return Ok(Reply::Cancelled),
                Ok(None) => return Ok(Reply::Cancelled),
                Ok(Some((turn, value))) if value.len() <= 65536 && !value.trim().is_empty() => {
                    out.string(&value);
                    turn
                }
                Ok(_) => return Ok(error("speech.recognize", bad())),
                Err(e) => return Ok(error("speech.recognize", e)),
            }
        };
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(out.0))
    }
}
/// A native registration is removed on Drop. The host must also remove it
/// when its window closes. This handle owns no registration on another window.
pub trait Shortcut: Send {
    fn active(&self) -> bool;
}
/// Implementations marshal to the UI thread and atomically check ownership,
/// foreground focus and a trusted gesture bound to this specific operation.
/// Both clipboard calls must consume the gesture even on platform failure.
pub trait InputHost: Send + Sync {
    fn paste(&self, window: i64, sequence: i64) -> ResultIo<String>;
    fn copy_text(&self, window: i64, sequence: i64, text: &str) -> ResultIo<()>;
    fn register(&self, window: i64, key: &str) -> ResultIo<Box<dyn Shortcut>>;
}
pub struct InputPolicy {
    pub host: Arc<dyn InputHost>,
    pub paste: bool,
    pub copy: bool,
    pub shortcuts: BTreeSet<String>,
}
#[derive(Default)]
struct State {
    last: BTreeMap<i64, i64>,
    registered: BTreeMap<(i64, i64), Box<dyn Shortcut>>,
    watching: bool,
}
pub(in crate::runtime::v5::allowed) struct Controls {
    owner: OnceLock<StrandId>,
    policy: InputPolicy,
    state: Mutex<State>,
}
impl Runtime {
    pub fn allow_input(
        &self,
        strand: &str,
        key: &str,
        policy: InputPolicy,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant desktop input".into());
        }
        self.install_allowed(
            strand,
            key,
            What::VoiceInput(Arc::new(Controls {
                owner: OnceLock::new(),
                policy,
                state: Mutex::default(),
            })),
            false,
            wait,
        )
    }
}
impl Controls {
    fn execute(
        self: &Arc<Self>,
        site: &Site,
        member: usize,
        data: &[u8],
        stop: &Stop,
    ) -> ResultIo<Vec<u8>> {
        let mut state = self.state.lock().map_err(|_| closed())?;
        let mut i = Input::new(data);
        let mut out = Output(vec![0]);
        if stop.stopped() {
            return Err(closed());
        }
        if member <= 1 {
            let mut gesture = section(&mut i)?;
            let win = gesture.i64().filter(|n| *n > 0).ok_or_else(bad)?;
            let seq = gesture.i64().filter(|n| *n > 0).ok_or_else(bad)?;
            if seq <= state.last.get(&win).copied().unwrap_or(0)
                || state.last.len() >= 4096 && !state.last.contains_key(&win)
            {
                return Err(denied());
            }
            match member {
                0 if self.policy.paste => {
                    let value = self.policy.host.paste(win, seq)?;
                    state.last.insert(win, seq);
                    if value.len() > 65536 {
                        return Err(bad());
                    }
                    out.string(&value);
                }
                1 if self.policy.copy => {
                    let text = i
                        .string()
                        .filter(|s| s.len() <= 65536 && !s.contains('\0'))
                        .ok_or_else(bad)?;
                    self.policy.host.copy_text(win, seq, &text)?;
                    state.last.insert(win, seq);
                }
                _ => return Err(denied()),
            }
        } else {
            let win = i.i64().filter(|n| *n > 0).ok_or_else(bad)?;
            if member == 3 {
                let id = i.i64().ok_or_else(bad)?;
                state.registered.remove(&(win, id));
            } else {
                let name = i
                    .string()
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .ok_or_else(bad)?;
                if !self.policy.shortcuts.contains(&name) {
                    return Err(denied());
                }
                state.registered.retain(|_, r| r.active());
                if state.registered.len() >= 64 {
                    return Err(io::ErrorKind::ResourceBusy.into());
                }
                static ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
                let id = ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if id <= 0 {
                    return Err(bad());
                }
                if !state.watching {
                    let hold = site
                        .gate
                        .enter(false, Arc::new(Stop::default()), None)
                        .ok_or_else(closed)?;
                    let weak = Arc::downgrade(self);
                    std::thread::Builder::new()
                        .name("x-shortcuts".into())
                        .spawn(move || {
                            while let Some(host) = weak.upgrade() {
                                let Ok(mut state) = host.state.lock() else {
                                    break;
                                };
                                if hold.stop.stopped() {
                                    state.registered.clear();
                                }
                                if state.registered.is_empty() {
                                    state.watching = false;
                                    break;
                                }
                                drop(state);
                                drop(host);
                                std::thread::sleep(Duration::from_millis(15));
                            }
                        })?;
                    state.watching = true;
                }
                let item = self.policy.host.register(win, &name)?;
                if stop.stopped() || !item.active() {
                    return Err(closed());
                }
                state.registered.insert((win, id), item);
                out.i64(id as u64);
            }
        }
        Ok(out.0)
    }
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn voice_input(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::VoiceInput(controls) = &site.what else {
            return Err("invalid input grant".into());
        };
        let op = [
            "input.paste",
            "input.copy_text",
            "input.register",
            "input.unregister",
        ][member];
        if *controls.owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Ok(error(op, denied()));
        }
        let controls = controls.clone();
        let data = Contract::VoiceInput.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let result = controls.execute(&site, member, &data, &turn.stop);
            (turn, result)
        });
        let Some(done) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (turn, result) = done.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(result.map(Reply::Done).unwrap_or_else(|e| error(op, e)))
    }
}
