//! 远程提供方与 v6 调用队列的交界。只有装配方能安装代理或导出 give。
use super::codec::Codec;
use super::*;
use std::{net::SocketAddr, sync::Weak};
use tokio::{
    net::TcpListener,
    task::{JoinHandle, JoinSet},
};
use x_remote::{Client, ClientSecurity, Interface, ServerSecurity};
use x_xir::wire::Decl;

pub(super) struct Contract {
    protocol: Interface,
    codec: Codec,
}
pub(super) fn prepare(h: &Header, m: &mut Metadata) -> Result<(), String> {
    if !m.info.types.contains("iface") {
        return Ok(());
    }
    let (u, errors) = x_xir::check(&m.info.types);
    if !errors.is_empty() {
        return Err(format!("RPC 类型表无效 {errors:?}"));
    }
    for i in u.ifaces.iter().filter(|i| i.remote) {
        let protocol = Interface::new(Decl::of(&u, &i.name)?)?;
        for port in h
            .needs
            .iter()
            .map(|n| &n.iface)
            .chain(h.gives.iter().map(|g| &g.iface))
            .filter(|p| p.name == i.name)
        {
            if port.major != i.major || port.chain != protocol.fingerprints() {
                return Err(format!("{} 的 remote 声明与镜像接口指纹不符", i.name));
            }
        }
        let codec = Codec::new(protocol.declaration())?;
        m.remotes
            .insert(i.name.clone(), Arc::new(Contract { protocol, codec }));
    }
    Ok(())
}
pub(in crate::runtime) struct Proxy {
    client: Client,
    contract: Arc<Contract>,
}
impl Proxy {
    pub(in crate::runtime) fn close(&self) {
        self.client.close()
    }
    pub(in crate::runtime) fn check(&self, plan: &Plan, iface: &IfaceInfo) -> Result<(), String> {
        let local = contract(plan, iface)?;
        x_xir::wire::compatible(
            local.protocol.declaration(),
            self.contract.protocol.declaration(),
        )
    }
}
impl Drop for Proxy {
    fn drop(&mut self) {
        self.close()
    }
}
fn contract(plan: &Plan, iface: &IfaceInfo) -> Result<Arc<Contract>, String> {
    plan.native
        .as_ref()
        .and_then(|m| m.remotes.get(&iface.name))
        .cloned()
        .ok_or_else(|| format!("接口 {} 没有标记 remote", iface.title()))
}

impl Call<'_> {
    pub(super) fn remote_target(&self, port: usize) -> Option<(Client, Arc<Contract>)> {
        if self.vm.spec.remotes.is_empty() {
            return None;
        }
        let key = self.vm.spec.needs.get(port)?;
        let st = self.vm.st();
        let f = st.strands.get(&self.vm.id)?;
        let id = Self::bound(f, key)?;
        let proxy = st.strands.get(&id)?.plan.native.as_ref()?.proxy.as_ref()?;
        let name = &f.needs.iter().find(|n| n.key == *key)?.iface.name;
        Some((
            proxy.client.clone(),
            self.vm.spec.remotes.get(name)?.clone(),
        ))
    }
    pub(super) async fn remote_call(
        &mut self,
        (client, contract): (Client, Arc<Contract>),
        member: usize,
        args: usize,
        ret: usize,
    ) -> Result<u64, String> {
        let stop = self.stop.clone();
        let temp = self.temp.clone();
        let result = async move {
            let codec = &contract.codec;
            let (input, output) = codec.calls.get(member).ok_or("远程成员越界")?;
            let data = codec.encode(
                input,
                guard::copy_in(args, input.size).ok_or("远程参数地址无效")?,
            )?;
            let answer = stop
                .until(client.call(member as u32, data))
                .await
                .ok_or("远程等待已取消")??;
            let bytes = codec.decode(output, answer, &temp)?;
            copy_out(ret, &bytes)
        }
        .await;
        match result {
            Ok(()) => Ok(0),
            Err(e) => {
                self.vm.log(format!("RPC 调用取消，{e}"));
                Ok(1)
            }
        }
    }
}

/// 监听句柄随宿主或导出键拆出而关闭。
pub struct RemoteServer {
    pub addr: SocketAddr,
    task: JoinHandle<()>,
}
impl Drop for RemoteServer {
    fn drop(&mut self) {
        self.task.abort()
    }
}
impl Runtime {
    /// 按已织入的消费方的 need 建立代理。握手过程中不持有编排锁。
    pub fn connect_remote(
        self: &Arc<Self>,
        consumer: StrandId,
        key: &str,
        addr: SocketAddr,
        security: ClientSecurity,
    ) -> Result<StrandId, String> {
        if self.clock.is_virtual() {
            return Err("offline：不能连接远程接口".into());
        }
        let (iface, contract) = {
            let st = self.st();
            let f = st.strands.get(&consumer).ok_or("消费方不存在")?;
            let n = f
                .needs
                .iter()
                .find(|n| n.key == key)
                .ok_or("消费方没有这个 need")?;
            (n.iface.clone(), contract(&f.plan, &n.iface)?)
        };
        let protocol = contract.clone();
        let client = scheduler::block_on(
            net::io()
                .spawn(async move { Client::connect(addr, &security, &protocol.protocol).await }),
        )
        .map_err(|e| e.to_string())??;
        let _orch = self.orch.lock();
        let header = Header {
            name: format!("remote.{key}"),
            needs: vec![],
            gives: vec![Give {
                key: key.to_owned(),
                iface,
            }],
        };
        let mut metadata = Metadata::default();
        metadata.info.abi_version = v6::VERSION;
        metadata.info.strand = header.name.clone();
        metadata.proxy = Some(Proxy {
            client: client.clone(),
            contract,
        });
        let plan = Arc::new(Plan {
            native: Some(Arc::new(metadata)),
            ..Default::default()
        });
        let id = {
            let mut inner = self.st();
            if !inner.strands.contains_key(&consumer) {
                return Err("握手期间消费方已拆出".into());
            }
            inner.admit_set(&[header.node(&plan)], &HashSet::new())?;
            Self::install_node(&mut inner, header, plan, None, Default::default())
        };
        let rt = Arc::downgrade(self);
        net::io().spawn(async move {
            client.closed().await;
            tokio::task::spawn_blocking(move || {
                if let Some(rt) = rt.upgrade() {
                    rt.unweave(id)
                }
            });
        });
        self.settle();
        Ok(id)
    }
    /// 只导出一个指定的接口。兼容换代保留已握手的连接。
    pub fn export_remote(
        self: &Arc<Self>,
        id: StrandId,
        key: &str,
        addr: SocketAddr,
        security: ServerSecurity,
    ) -> Result<RemoteServer, String> {
        if self.clock.is_virtual() {
            return Err("offline：不能导出远程接口".into());
        }
        if matches!(security, ServerSecurity::Loopback) && !addr.ip().is_loopback() {
            return Err("明文 RPC 只允许回环监听".into());
        }
        let _orch = self.orch.lock();
        let socket = std::net::TcpListener::bind(addr).map_err(|e| e.to_string())?;
        let addr = socket.local_addr().map_err(|e| e.to_string())?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let _enter = net::io().enter();
        let listener = TcpListener::from_std(socket).map_err(|e| e.to_string())?;
        let rx = {
            let mut st = self.st();
            let f = st.strands.get_mut(&id).ok_or("提供方不存在")?;
            if f.state != State::Active {
                return Err("提供方未激活".into());
            }
            let give = f
                .gives
                .iter()
                .find(|g| g.key == key)
                .ok_or("提供方没有这个 give")?;
            let (tx, rx) = watch::channel(Route {
                id,
                contract: contract(&f.plan, &give.iface)?,
            });
            f.exports.0.retain(|(_, s)| !s.is_closed());
            f.exports.0.push((key.to_owned(), tx));
            rx
        };
        let ep = Arc::new(Endpoint {
            rt: Arc::downgrade(self),
            key: key.into(),
        });
        let task = net::io().spawn(ep.run(listener, security, rx));
        Ok(RemoteServer { addr, task })
    }
}

use tokio::sync::watch;
#[derive(Clone)]
struct Route {
    id: StrandId,
    contract: Arc<Contract>,
}
/// 只把导出权传给显式 Replace 的后继和回滚镜像，不会自动授权同名的新线。
#[derive(Default, Clone)]
pub(in crate::runtime) struct Exports(Vec<(String, watch::Sender<Route>)>);
impl Exports {
    pub(in crate::runtime) fn publish(&mut self, id: StrandId, plan: &Plan, gives: &[Give]) {
        self.0.retain(|(key, tx)| {
            let Some(g) = gives.iter().find(|g| &g.key == key) else {
                return false;
            };
            let Ok(contract) = contract(plan, &g.iface) else {
                return false;
            };
            tx.send(Route { id, contract }).is_ok()
        })
    }
}

struct Endpoint {
    rt: Weak<Runtime>,
    key: String,
}
struct CancelJob(Stop);
impl Drop for CancelJob {
    fn drop(&mut self) {
        self.0.cancel()
    }
}
impl Endpoint {
    async fn run(
        self: Arc<Self>,
        listener: TcpListener,
        security: ServerSecurity,
        mut rx: watch::Receiver<Route>,
    ) {
        let mut sessions = JoinSet::new();
        loop {
            tokio::select! {
                changed=rx.changed()=>if changed.is_err(){return},
                Some(_)=sessions.join_next(),if !sessions.is_empty()=>(),
                incoming=listener.accept()=>{
                    let Ok((s,_))=incoming else{break};
                    if sessions.len()>=64{continue}
                    let ep=self.clone();
                    let security=security.clone();
                    let route=rx.clone();
                    sessions.spawn(async move{
                        if let Err(msg)=ep.session(s,security,route).await{
                            if let Some(rt)=ep.rt.upgrade(){
                                let mut st=rt.st();
                                let id=st.provider_of(&ep.key,0).unwrap_or_default();
                                let name=st.name(id);
                                st.events.push(Event::Log{id,name,msg});
                            }
                        }
                    });
                }
            }
        }
    }
    async fn session(
        self: &Arc<Self>,
        socket: tokio::net::TcpStream,
        security: ServerSecurity,
        mut rx: watch::Receiver<Route>,
    ) -> Result<(), String> {
        let first = rx.borrow_and_update().contract.clone();
        let session = x_remote::accept(socket, &security, &first.protocol).await?;
        let consumer = Arc::new(session.consumer().clone());
        let route = rx.clone();
        let run = session.run(|member, body| {
            self.clone()
                .call(route.clone(), consumer.clone(), member as usize, body)
        });
        tokio::pin!(run);
        loop {
            tokio::select! {
                biased;
                changed=rx.changed()=>{
                    if changed.is_err(){return Ok(())}
                    x_xir::wire::compatible(&consumer,rx.borrow().contract.protocol.declaration())?;
                }
                result=&mut run=>return result,
            }
        }
    }
    async fn call(
        self: Arc<Self>,
        rx: watch::Receiver<Route>,
        consumer: Arc<Decl>,
        member: usize,
        body: Vec<u8>,
    ) -> Result<Vec<u8>, String> {
        let rt = self.rt.upgrade().ok_or("宿主已退出")?;
        // 和 HTTP 共用换线门。切换前让旧调用走完，切换后的第一条请求直接选新实例。
        let _route = rt.gateway.route.read().await;
        let Route { id, contract } = rx.borrow().clone();
        x_xir::wire::compatible(&consumer, contract.protocol.declaration())?;
        let codec = &contract.codec;
        let (input, output) = codec.calls.get(member).ok_or("远程成员越界")?;
        let stop = CancelJob(Stop::for_request());
        let (vm, queue) = rt.v6_tool(id)?.ok_or("需要 v6 提供方")?;
        let (this, entry) = {
            let st = rt.st();
            let table = st
                .strands
                .get(&id)
                .and_then(|f| f.native.as_ref())
                .and_then(|n| n.ports.get(&self.key))
                .ok_or("提供方已拆出")?;
            (table[0], *table.get(member + 1).ok_or("没有这个成员")?)
        };
        let heap = Heap::new(vm.heap.live.clone());
        let out = ToolOutput {
            args: codec.decode(input, body, &heap)?,
            result: vec![0; output.size],
            _temp: heap,
            _reader: None,
            _lease: None,
            draft: None,
        };
        let result = rt
            .start_cancellable(vm, queue, entry, this, out, stop.0.clone())?
            .await?;
        codec.encode(output, result.result)
    }
}
