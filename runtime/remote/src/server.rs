use super::*;
use std::future::Future;
use tokio::task::JoinSet;

pub struct Session {
    socket: security::Stream,
    consumer: x_xir::wire::Decl,
}
pub async fn accept(s: TcpStream, security: &ServerSecurity, iface: &Interface) -> Result<Session> {
    timeout(HANDSHAKE, async {
        let mut s = security.accept(s).await?;
        let hello = Frame::read(&mut s).await?;
        match iface.accept(&hello) {
            Ok(consumer) => {
                Frame::new(READY, 0, iface.hello(consumer.iface.members.len() + 1)?)
                    .send(&mut s)
                    .await?;
                Ok(Session {
                    socket: s,
                    consumer,
                })
            }
            Err(e) => {
                Frame::error(REJECT, 0, e.clone()).send(&mut s).await?;
                Err(e)
            }
        }
    })
    .await
    .map_err(|_| "the RPC handshake timed out")?
}
impl Session {
    pub fn consumer(&self) -> &x_xir::wire::Decl {
        &self.consumer
    }
    /// 停止此 Future 将关闭连接并取消全部处理任务。调用方须限制连接数。
    pub async fn run<F, T>(self, dispatch: F) -> Result<()>
    where
        F: Fn(u32, Vec<u8>) -> T,
        T: Future<Output = Result<Vec<u8>>> + Send + 'static,
    {
        let members = self.consumer.iface.members.len() as u32;
        let (r, w) = tokio::io::split(self.socket);
        let (out, rx) = Outbox::new();
        tokio::select! {
            done=write_loop(w,rx)=>done,
            done=requests(r,out,members,dispatch)=>done,
        }
    }
}

async fn requests<F, T>(
    mut r: impl AsyncRead + Unpin,
    out: Outbox,
    members: u32,
    dispatch: F,
) -> Result<()>
where
    F: Fn(u32, Vec<u8>) -> T,
    T: Future<Output = Result<Vec<u8>>> + Send + 'static,
{
    let mut last = 0u64;
    let mut pending = HashMap::<u64, oneshot::Sender<()>>::new();
    let mut tasks = JoinSet::<Frame>::new();
    let bytes = Arc::new(Semaphore::new(2 * MAX_BODY));
    loop {
        // 回答可能在一帧读到一半时就绪，不能丢弃 read_exact 的进度。
        let next = receive(&mut r);
        tokio::pin!(next);
        let f = loop {
            tokio::select! {
                done=tasks.join_next(),if !tasks.is_empty()=>{
                    let answer=done.unwrap().map_err(err)?;
                    pending.remove(&answer.id);
                    out.reply(answer).await?;
                }
                f=&mut next=>break f?,
            }
        };
        let id = f.id;
        match f.kind {
            PING => out.push(Frame::new(PONG, 0, vec![]))?,
            PONG => (),
            CANCEL if id <= last => {
                if let Some(cancel) = pending.remove(&id) {
                    let _ = cancel.send(());
                }
            }
            CALL if last.checked_add(1) == Some(id) && f.member < members => {
                last = id;
                let quota = bytes.clone().try_acquire_many_owned(f.data.len() as u32);
                if tasks.len() >= LIMIT || quota.is_err() {
                    out.reply(Frame::error(FAIL, id, "the RPC provider is busy".into()))
                        .await?;
                    continue;
                }
                let (tx, rx) = oneshot::channel();
                pending.insert(id, tx);
                let job = dispatch(f.member, f.data);
                tasks.spawn(async move {
                    let _quota = quota;
                    let reply = tokio::select! {
                        biased;
                        _=rx=>Err("the RPC call was cancelled".into()),
                        answer=job=>answer,
                    };
                    match reply {
                        Ok(data) if data.len() <= MAX_BODY => Frame::new(RETURN, id, data),
                        Ok(_) => Frame::error(FAIL, id, "the RPC result is too large".into()),
                        Err(e) => Frame::error(FAIL, id, e),
                    }
                });
            }
            _ => return Err("invalid kind, number or member in an RPC request".into()),
        }
    }
}
