//! 显式启动的 HTTP/1.1 网关。连接属于监听地址，每次请求重新找当前提供方。
use super::*;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use std::{convert::Infallible, sync::Weak};
use tokio::{
    net::TcpListener,
    sync::{RwLock, Semaphore},
    task::{JoinHandle, JoinSet},
};
type Reply = hyper::Response<Full<Bytes>>;

#[derive(Default)]
pub(in crate::runtime) struct Gateway {
    listeners: Mutex<BTreeMap<String, JoinHandle<()>>>,
    pub(in crate::runtime) route: RwLock<()>,
}
impl Gateway {
    pub(in crate::runtime) fn drain(&self) -> tokio::sync::RwLockWriteGuard<'_, ()> {
        scheduler::block_on(self.route.write())
    }
}
/// [`Runtime::listen`] 试过的一个地址。
#[derive(Debug, Clone)]
pub struct Listening {
    pub strand: String,
    /// 镜像里写的地址。
    pub declared: String,
    /// 实际监听的地址，或者打不开的原因。
    pub address: Result<std::net::SocketAddr, String>,
}

fn open(bind: &str) -> Result<TcpListener, String> {
    x_xir::check_listen_addr(bind)?;
    open_checked(bind)
}
fn open_checked(bind: &str) -> Result<TcpListener, String> {
    let bind = if bind.starts_with(':') {
        format!("0.0.0.0{bind}")
    } else {
        bind.to_owned()
    };
    let socket =
        std::net::TcpListener::bind(&bind).map_err(|e| format!("cannot listen on {bind}: {e}"))?;
    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
    let _enter = io().enter();
    TcpListener::from_std(socket).map_err(|e| e.to_string())
}

impl Drop for Gateway {
    fn drop(&mut self) {
        for t in self.listeners.get_mut().unwrap().values() {
            t.abort()
        }
    }
}
impl Runtime {
    fn routes(&self, active_only: bool) -> BTreeMap<String, (StrandId, String)> {
        let st = self.st();
        let mut routes = BTreeMap::new();
        for (&id, f) in &st.strands {
            if f.retired || f.state == State::Failed || (active_only && f.state != State::Active) {
                continue;
            }
            if let Some(spec) = &f.plan.native {
                for (addr, key) in &spec.info.listens {
                    routes.insert(addr.clone(), (id, key.clone()));
                }
            }
        }
        routes
    }
    pub(in crate::runtime) fn prune_listeners(&self) {
        let mut listeners = self.gateway.listeners.lock().unwrap();
        if listeners.is_empty() {
            return;
        }
        let routes = self.routes(false);
        listeners.retain(|addr, t| {
            if routes.contains_key(addr) {
                true
            } else {
                t.abort();
                false
            }
        });
    }
    /// 仅在部署者显式启用时开端口，覆盖项以镜像的原地址为键。
    pub fn start_http(
        self: &Arc<Self>,
        overrides: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: a test cannot start an HTTP server".into());
        }
        let _orch = self.orch.lock();
        let routes = self.routes(true);
        if routes.is_empty() {
            return Err("there is no active `listen` declaration".into());
        }
        let mut listeners = self.gateway.listeners.lock().unwrap();
        let mut pending = vec![];
        for key in overrides.keys() {
            if !routes.contains_key(key) {
                return Err(format!(
                    "the override names an undeclared listen address {key}"
                ));
            }
        }
        for addr in routes.keys() {
            if listeners.contains_key(addr) {
                continue;
            }
            pending.push((addr.clone(), open(overrides.get(addr).unwrap_or(addr))?));
        }
        for (addr, socket) in pending {
            listeners.insert(
                addr.clone(),
                io().spawn(serve(Arc::downgrade(self), addr, socket)),
            );
        }
        Ok(())
    }
    /// 给激活了、还没有监听的线开端口，返回这次试过的每一个地址。一个打不开不影响别的。
    /// 供长期运行的宿主反复调用，因为线可能后来才激活，也可能换成监听别的地址的版本。
    pub fn listen(self: &Arc<Self>, overrides: &BTreeMap<String, String>) -> Vec<Listening> {
        if self.clock.is_virtual() {
            return vec![];
        }
        let _orch = self.orch.lock();
        let mut listeners = self.gateway.listeners.lock().unwrap();
        let mut tried = vec![];
        for (declared, (id, _)) in self.routes(true) {
            if listeners.contains_key(&declared) {
                continue;
            }
            // 覆盖项的端口可以写 0，由系统挑一个空的，结果里有实际的端口。
            let opened = match overrides.get(&declared).map(|a| (a, a.strip_suffix(":0"))) {
                Some((bind, Some(host))) => {
                    x_xir::check_listen_addr(&format!("{host}:1")).and_then(|_| open_checked(bind))
                }
                Some((bind, None)) => open(bind),
                None => open(&declared),
            };
            let address = opened.and_then(|socket| {
                let address = socket.local_addr().map_err(|e| e.to_string())?;
                let task = serve(Arc::downgrade(self), declared.clone(), socket);
                listeners.insert(declared.clone(), io().spawn(task));
                Ok(address)
            });
            tried.push(Listening {
                strand: self.st().name(id),
                declared,
                address,
            });
        }
        tried
    }
    async fn handle_http(&self, addr: &str, req: Request) -> Result<Response, String> {
        let _route = self.gateway.route.read().await;
        let (id, key) = self
            .routes(true)
            .remove(addr)
            .ok_or("the service is not active")?;
        let (vm, queue) = self.v6_tool(id)?.ok_or("the interface is not v6")?;
        let (this, entry) = {
            let st = self.st();
            let table = st
                .strands
                .get(&id)
                .and_then(|s| s.native.as_ref())
                .and_then(|n| n.ports.get(&key))
                .ok_or("the provider is gone")?;
            (table[0], table[1])
        };
        let heap = Heap::new(vm.heap.live.clone());
        let out = ToolOutput {
            args: wire::encode_request(&heap, req)?,
            result: vec![0; 32],
            _temp: heap,
            _lease: None,
            draft: None,
        };
        let out = self
            .start_cancellable(vm, queue, entry, this, out, Stop::for_request())?
            .await?;
        wire::response(out.bytes())
    }
}

async fn serve(rt: Weak<Runtime>, addr: String, listener: TcpListener) {
    let capacity = Arc::new(Semaphore::new(1024));
    let mut connections = JoinSet::new();
    loop {
        while connections.try_join_next().is_some() {}
        let Ok((stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(10)).await;
            continue;
        };
        let (runtime, key, slots) = (rt.clone(), addr.clone(), capacity.clone());
        connections.spawn(async move {
            let service = service_fn(move |req| {
                let (rt, key, slots) = (runtime.clone(), key.clone(), slots.clone());
                async move {
                    let r = dispatch(rt, key, slots, req).await.unwrap_or_else(|code| {
                        hyper::Response::builder()
                            .status(code)
                            .body(Full::default())
                            .unwrap()
                    });
                    Ok::<_, Infallible>(r)
                }
            });
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}
async fn dispatch(
    rt: Weak<Runtime>,
    key: String,
    slots: Arc<Semaphore>,
    req: hyper::Request<Incoming>,
) -> Result<Reply, u16> {
    let permit = slots.try_acquire_owned().map_err(|_| 503u16)?;
    let (parts, body) = req.into_parts();
    if !METHODS.contains(&parts.method) {
        return Err(405);
    }
    let url = parts
        .uri
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_owned();
    let headers = parts
        .headers
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    let body = Limited::new(body, LIMIT)
        .collect()
        .await
        .map_err(|_| 413u16)?
        .to_bytes()
        .to_vec();
    let req = Request {
        method: parts.method,
        url,
        headers,
        body,
        timeout: Duration::ZERO,
    };
    let rt = rt.upgrade().ok_or(503u16)?;
    // 断开客户端不会丢弃正在运行的帧，也不会让换线提早进入。
    let r = io()
        .spawn(async move {
            let _permit = permit;
            rt.handle_http(&key, req).await
        })
        .await
        .map_err(|_| 500u16)?
        .map_err(|_| 500u16)?;
    let mut out = hyper::Response::builder().status(r.status);
    for (name, v) in r.headers {
        if valid_header(&name) {
            out = out.header(name, v)
        }
    }
    out.body(Full::new(Bytes::from(r.body))).map_err(|_| 500u16)
}
