use super::*;
use std::sync::{Mutex, Weak};
use tokio::sync::watch;

type Reply = oneshot::Sender<Result<Vec<u8>>>;
#[derive(Default)]
struct Pending {
    last: u64,
    calls: HashMap<u64, Reply>,
}
struct State {
    pending: Mutex<Pending>,
    out: Outbox,
    members: u32,
    close: watch::Sender<bool>,
}
/// 可在 X 调度器上等待，只有网络驱动任务需要 Tokio 上下文。
#[derive(Clone)]
pub struct Client(Arc<State>);

impl Client {
    pub async fn connect(
        addr: SocketAddr,
        security: &ClientSecurity,
        iface: &Interface,
    ) -> Result<Self> {
        let hello = iface.hello(iface.chain.len())?;
        let socket = timeout(HANDSHAKE, async {
            let mut s = security.connect(addr).await?;
            Frame::new(HELLO, 0, hello.clone()).send(&mut s).await?;
            let ack = Frame::read(&mut s).await?;
            match ack.kind {
                READY => {
                    iface.accept(&ack)?;
                    Ok(s)
                }
                REJECT => Err(String::from_utf8_lossy(&ack.data).into_owned()),
                _ => Err("the RPC server did not confirm the interface fingerprint".to_string()),
            }
        })
        .await
        .map_err(|_| "the RPC connection or handshake timed out")??;
        let (out, rx) = Outbox::new();
        let (close, mut closing) = watch::channel(false);
        let client = Arc::new(State {
            pending: Mutex::default(),
            members: iface.chain.len() as u32 - 1,
            out,
            close,
        });
        let weak = Arc::downgrade(&client);
        tokio::spawn(async move {
            let (r, w) = tokio::io::split(socket);
            let result = tokio::select! {
                r=read_loop(r,&weak)=>r,
                r=write_loop(w,rx)=>r,
                _=closing.changed()=>Ok(()),
            };
            if let Some(s) = weak.upgrade() {
                let reason = result
                    .err()
                    .unwrap_or_else(|| "the RPC connection is closed".to_owned());
                let calls = std::mem::take(&mut s.pending.lock().unwrap().calls);
                for (_, tx) in calls {
                    let _ = tx.send(Err(reason.clone()));
                }
            }
        });
        Ok(Self(client))
    }
    pub async fn call(&self, member: u32, data: Vec<u8>) -> Result<Vec<u8>> {
        if member >= self.0.members || data.len() > MAX_BODY {
            return Err("the RPC member or argument length is out of bounds".into());
        }
        let (tx, rx) = oneshot::channel();
        let id = {
            // 编号分配、发送顺序和注册回答在同一把锁内完成。
            let mut p = self.0.pending.lock().unwrap();
            if p.calls.len() >= LIMIT {
                return Err("too many RPC calls at the same time".into());
            }
            let id = p.last.checked_add(1).ok_or("no more RPC call numbers")?;
            self.0.out.push(Frame {
                kind: CALL,
                id,
                member,
                data,
            })?;
            p.last = id;
            p.calls.insert(id, tx);
            id
        };
        let mut guard = Cancel(&self.0, id);
        let answer = rx.await;
        guard.1 = 0;
        answer.map_err(|_| "the RPC connection was lost")?
    }
    pub fn close(&self) {
        self.0.close.send_replace(true);
    }
    pub async fn closed(&self) {
        self.0.out.send.closed().await
    }
}
struct Cancel<'a>(&'a State, u64);
impl Drop for Cancel<'_> {
    fn drop(&mut self) {
        if self.1 != 0 && self.0.out.push(Frame::new(CANCEL, self.1, vec![])).is_err() {
            self.0.close.send_replace(true);
        }
    }
}
async fn read_loop(mut r: impl AsyncRead + Unpin, client: &Weak<State>) -> Result<()> {
    loop {
        let f = receive(&mut r).await?;
        let Some(s) = client.upgrade() else {
            return Ok(());
        };
        match f.kind {
            PING => s.out.push(Frame::new(PONG, 0, vec![]))?,
            PONG => (),
            RETURN | FAIL => {
                let tx = s
                    .pending
                    .lock()
                    .unwrap()
                    .calls
                    .remove(&f.id)
                    .ok_or("invalid number in the RPC reply")?;
                let answer = if f.kind == RETURN {
                    Ok(f.data)
                } else {
                    Err(String::from_utf8(f.data).map_err(err)?)
                };
                let _ = tx.send(answer);
            }
            _ => return Err("invalid kind of RPC reply".into()),
        }
    }
}
