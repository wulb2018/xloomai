//! 每代一个邮箱，固定在两条专用线程之一。等待截止不占阻塞池或调用许可。
use super::*;
use std::sync::Condvar;
use tokio::sync::{mpsc, oneshot};
mod state;
use state::{Request, State};

#[derive(Default)]
struct Signal {
    ready: bool,
    closed: bool,
}

/// 嵌入者的单消费者通知。只提示重新检查待领结果，不能据此推算消息数。
#[derive(Clone, Default)]
pub struct EventWake(Arc<(Mutex<Signal>, Condvar)>);

impl EventWake {
    fn signal(&self, closed: bool) {
        let (lock, cv) = &*self.0;
        let mut s = lock.lock().unwrap();
        if !s.ready || closed {
            s.closed |= closed;
            s.ready = true;
            cv.notify_all();
        }
    }
    /// 有新终态返回 Some(true)，超时 Some(false)，提供方已退出返回 None。
    pub fn wait(&self, timeout: Duration) -> Option<bool> {
        let (lock, cv) = &*self.0;
        let mut s = lock.lock().unwrap();
        let start = Instant::now();
        while !s.ready && !s.closed {
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Some(false);
            }
            s = cv
                .wait_timeout(s, left.min(Duration::from_secs(86400)))
                .unwrap()
                .0;
        }
        if s.closed {
            return None;
        }
        s.ready = false;
        Some(true)
    }
}

struct Work {
    request: Request,
    turn: Turn,
    reply: oneshot::Sender<(Vec<u8>, Turn)>,
}

pub(super) struct Events {
    lane: tokio::runtime::Handle,
    tx: mpsc::Sender<Work>,
    rx: Mutex<Option<mpsc::Receiver<Work>>>,
    wake: EventWake,
}

fn lane() -> Result<tokio::runtime::Handle, String> {
    static LANES: [OnceLock<Result<tokio::runtime::Handle, String>>; 2] =
        [const { OnceLock::new() }; 2];
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let i = NEXT.fetch_add(1, Ordering::Relaxed) % LANES.len();
    LANES[i]
        .get_or_init(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .map_err(|e| e.to_string())?;
            let handle = rt.handle().clone();
            std::thread::Builder::new()
                .name(format!("x-events-{i}"))
                .spawn(move || rt.block_on(std::future::pending::<()>()))
                .map_err(|e| e.to_string())?;
            Ok(handle)
        })
        .clone()
}

impl Runtime {
    /// 为该依赖建立独立的实时消息提供方。用 revoke_local 收回。
    pub fn allow_events(
        &self,
        strand: &str,
        key: &str,
        wait: Duration,
    ) -> Result<EventWake, String> {
        if self.clock.is_virtual() {
            return Err("offline: use FakeEvents".into());
        }
        let (events, wake) = Events::new()?;
        self.install_allowed(strand, key, What::Events(events), false, wait)?;
        Ok(wake)
    }
}

impl Events {
    pub(super) fn new() -> Result<(Self, EventWake), String> {
        let (tx, rx) = mpsc::channel(AT_ONCE as usize);
        let wake = EventWake::default();
        let events = Self {
            lane: lane()?,
            tx,
            rx: Mutex::new(Some(rx)),
            wake: wake.clone(),
        };
        Ok((events, wake))
    }
    pub(super) fn start(&self, gate: &Arc<Gate>) {
        let rx = self.rx.lock().unwrap().take().unwrap();
        let wake = self.wake.clone();
        let worker = gate.enter(false, Arc::new(Stop::default()), None).unwrap();
        let start = Instant::now();
        self.lane.spawn(async move {
            worker.stop.until(serve(rx, &wake, start)).await;
            wake.signal(true);
            drop(worker);
        });
    }
}

async fn serve(mut rx: mpsc::Receiver<Work>, wake: &EventWake, start: Instant) {
    let now = || start.elapsed().as_millis().min(i64::MAX as u128) as i64;
    let mut state = State::default();
    loop {
        let msg = if let Some(deadline) = state.next() {
            let delay = Duration::from_millis((deadline - now()).clamp(0, 86_400_000) as u64);
            match tokio::time::timeout(delay, rx.recv()).await {
                Ok(m) => m,
                Err(_) => {
                    state.settle(now(), wake);
                    continue;
                }
            }
        } else {
            rx.recv().await
        };
        let Some(Work {
            request,
            turn,
            reply,
        }) = msg
        else {
            break;
        };
        if turn.stop.stopped() || !turn.accepts(false) || reply.is_closed() {
            continue;
        }
        let time = now();
        state.settle(time, wake);
        let result = state.execute(request, time, wake);
        let _ = reply.send((result, turn));
    }
}

impl Call<'_> {
    pub(super) async fn events(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Events(events) = &site.what else {
            return Err("invalid event grant".into());
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let stop = turn.stop.clone();
        let request = Request::decode(member, input, mem)?;
        let (reply, rx) = oneshot::channel();
        // 每份消息持有八个许可之一，队列不会无界增长。
        if events
            .tx
            .try_send(Work {
                request,
                turn,
                reply,
            })
            .is_err()
        {
            return Ok(Reply::Cancelled);
        }
        let Some(Ok((data, turn))) = stop.until(rx).await else {
            return Ok(Reply::Cancelled);
        };
        if self.interrupted() || !turn.accepts(false) {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(data))
    }
}
