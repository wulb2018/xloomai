//! N2 远程接口传输层。字节协议见本目录 README.md。
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{mpsc, oneshot, OwnedSemaphorePermit, Semaphore},
    time::timeout,
};
use x_abi::Fingerprint;
mod client;
mod frame;
mod security;
mod server;
pub use client::Client;
use frame::*;
pub use security::{ClientSecurity, ServerSecurity};
pub use server::{accept, Session};

pub const MAX_BODY: usize = x_xir::wire::MAX_BYTES;
const LIMIT: usize = 64;
const HANDSHAKE: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_secs(10);
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Debug)]
pub struct Interface {
    decl: x_xir::wire::Decl,
    /// 含 this 和每个 fn 的 ABI 前缀指纹。
    chain: Vec<Fingerprint>,
}

// 控制队列长度和总字节数。若写者跟不上，不得静默丢失 Cancel 或终态帧。
type Item = (Frame, OwnedSemaphorePermit);
#[derive(Clone)]
struct Outbox {
    send: mpsc::Sender<Item>,
    bytes: Arc<Semaphore>,
}
impl Outbox {
    fn new() -> (Self, mpsc::Receiver<Item>) {
        let (send, rx) = mpsc::channel(2 * LIMIT + 8);
        (
            Self {
                send,
                bytes: Arc::new(Semaphore::new(2 * MAX_BODY)),
            },
            rx,
        )
    }
    fn push(&self, f: Frame) -> Result<()> {
        let quota = self
            .bytes
            .clone()
            .try_acquire_many_owned(f.data.len() as u32)
            .map_err(|_| "too many bytes in the RPC write queue")?;
        self.send
            .try_send((f, quota))
            .map_err(|_| "the RPC write queue is closed or full".into())
    }

    // 结果占满字节配额时，控制消息仍有独立的槽位。单个 Fail 最多 4096 字节。
    async fn reply(&self, mut frame: Frame) -> Result<()> {
        let bytes = if frame.kind == RETURN {
            frame.data.len()
        } else {
            0
        };
        let quota = match self.bytes.clone().try_acquire_many_owned(bytes as u32) {
            Ok(quota) => quota,
            Err(_) => {
                frame = Frame::error(FAIL, frame.id, "the RPC result queue is full".into());
                self.bytes
                    .clone()
                    .acquire_many_owned(0)
                    .await
                    .map_err(err)?
            }
        };
        self.send.send((frame, quota)).await.map_err(err)
    }
}
async fn write_loop(mut w: impl AsyncWrite + Unpin, mut rx: mpsc::Receiver<Item>) -> Result<()> {
    loop {
        let ping = Frame::new(PING, 0, vec![]);
        let item = timeout(HEARTBEAT, rx.recv()).await;
        let frame = match &item {
            Ok(Some((f, _))) => f,
            Ok(None) => return Ok(()),
            Err(_) => &ping,
        };
        frame.send(&mut w).await?;
    }
}
async fn receive(r: &mut (impl AsyncRead + Unpin)) -> Result<Frame> {
    Frame::read(r).await
}
