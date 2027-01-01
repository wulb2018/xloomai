//! 由嵌入者在编译时链接的同步适配器。接口声明与调用入口成对注册。
use super::*;
mod private;

enum Handler {
    Static(Invoke),
    Private(Arc<private::Private>),
    Bound(crate::binding::Bound),
}
type Invoke = fn(usize, &[u8]) -> Result<Vec<u8>, String>;

/// 可信适配器。只接收宿主复制的值，不直接接触镜像的指针。
pub struct NativeAdapter {
    abi: Abi,
    invoke: Handler,
    // 只缓存最后一次通过检查的调用方，不让旧镜像因放行而常驻。
    checked: Mutex<Option<std::sync::Weak<Metadata>>>,
}

impl NativeAdapter {
    /// 供生成代码使用。一个 XIR 库只声明一个本地 NativeApi@1。
    pub fn new(xir: &str, invoke: Invoke) -> Result<Self, String> {
        Self::parse(xir, Handler::Static(invoke))
    }

    pub(crate) fn bound(xir: &str, bound: crate::binding::Bound) -> Result<Self, String> {
        Self::parse(xir, Handler::Bound(bound))
    }

    fn parse(xir: &str, invoke: Handler) -> Result<Self, String> {
        let (unit, errors) = x_xir::check(xir);
        if !errors.is_empty() {
            return Err(format!("invalid native interface declaration: {errors:?}"));
        }
        let [iface] = unit.ifaces.as_slice() else {
            return Err("a native adapter needs one interface".into());
        };
        let private = matches!(invoke, Handler::Private(_));
        if iface.major != 1
            || (!private && !iface.name.ends_with(".NativeApi"))
            || (private && (iface.name.starts_with("std.") || iface.name.ends_with(".NativeApi")))
            || iface.remote
            || iface.members.is_empty()
            || iface.members.iter().any(|m| {
                m.fire == private
                    || m.pay
                    || m.commutes
                    || (private && m.kind != x_xir::MemberKind::Fn)
            })
        {
            return Err(if private {
                "expected a separate local private value interface"
            } else {
                "expected a local, synchronous NativeApi@1 effect interface"
            }
            .into());
        }
        let codec = Codec::local(&Decl {
            iface: iface.clone(),
            types: unit.types.clone(),
        })?;
        Ok(Self {
            abi: (unit, codec),
            invoke,
            checked: Mutex::default(),
        })
    }

    pub(super) fn name(&self) -> &str {
        &self.abi.0.ifaces[0].name
    }

    pub(super) fn matches(&self, iface: &IfaceInfo) -> bool {
        // 提供方匹配只比较接口。记录的完整类型表在调用前单独核对。
        same_interface(&self.abi.0, iface).is_ok()
    }

    pub(super) fn check(&self, iface: &IfaceInfo, metadata: &Arc<Metadata>) -> Result<(), String> {
        let mut checked = self.checked.lock().unwrap();
        if let Some(old) = &*checked {
            if old.as_ptr() == Arc::as_ptr(metadata) {
                return Ok(());
            }
            if matches!(self.invoke, Handler::Private(_)) {
                return Err(
                    "the image that calls the private session was replaced; grant it again".into(),
                );
            }
            if matches!(self.invoke, Handler::Bound(_)) {
                return Err(
                    "the image that calls the dynamic library was replaced; grant it again".into(),
                );
            }
        }
        let (actual, errors) = x_xir::check(&metadata.info.types);
        if !errors.is_empty() {
            return Err("invalid type table of the caller".into());
        }
        same_layout(&self.abi.0, iface, &actual.types, &[])?;
        *checked = Some(Arc::downgrade(metadata));
        Ok(())
    }
}

impl Runtime {
    /// 显式授权该线的指定依赖使用适配器。收回和排空沿用 revoke_local。
    pub fn allow_native(
        &self,
        strand: &str,
        key: &str,
        adapter: NativeAdapter,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant native adapters".into());
        }
        self.install_allowed(strand, key, What::Native(Arc::new(adapter)), false, wait)
    }
}

impl Call<'_> {
    pub(super) async fn call_native(
        &mut self,
        site: &Site,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let What::Native(adapter) = &site.what else {
            return Err("invalid native grant".into());
        };
        let codec = &adapter.abi.1;
        let (input, output) = codec
            .calls
            .get(member)
            .filter(|_| !act)
            .ok_or("invalid native member")?;
        let mem = guard::copy_in(args, input.size).ok_or("invalid native argument address")?;
        let Some(turn) = self.turn(site).await else {
            return Ok(1);
        };
        // 跨 Runtime 的同步适配器共用 FIFO 名额。排队不占 x-io 阻塞线程，
        // 调用方放弃等待也不能提前归还仍在 C 中使用的名额。
        static BLOCKING: Semaphore = Semaphore::const_new(16);
        let Some(Ok(permit)) = turn.stop.until(BLOCKING.acquire()).await else {
            return Ok(1);
        };
        let data = codec.encode(input, mem)?;
        if let Handler::Private(service) = &adapter.invoke {
            service.attach(&self.vm, site)?;
        }
        let undo = self.undo;
        let adapter = adapter.clone();
        let stop = turn.stop.clone();
        let child = Arc::new(crate::child::Stop::default());
        let worker = child.clone();
        let cancel = match &adapter.invoke {
            Handler::Bound(b) => b.cancellation()?,
            _ => None,
        };
        let signal = cancel.clone();
        let mut work = net::io().spawn_blocking(move || {
            let _permit = permit;
            if turn.stop.stopped() || !turn.accepts(undo) {
                return None;
            }
            let value = match &adapter.invoke {
                Handler::Static(invoke) => invoke(member, &data),
                Handler::Private(service) => service.invoke(member, &data, &turn),
                Handler::Bound(binding) => {
                    binding.invoke(member, &data, &worker, signal.as_deref())
                }
            };
            Some((value, turn))
        });
        let result = if let Some(result) = stop.until(&mut work).await {
            result
        } else {
            child.now();
            if let Some(event) = cancel {
                event.signal()
            }
            if let What::Native(native) = &site.what {
                if let Handler::Private(service) = &native.invoke {
                    service.stop()
                }
            }
            work.await
        }
        .map_err(|e| format!("the native adapter stopped: {e}"))?;
        // 已进入 C 的调用必须等实际返回。撤销或换线不再交付其结果。
        let Some((result, turn)) = result else {
            return Ok(1);
        };
        if self.interrupted() || !site.gate.accepts(self.undo) {
            return Ok(1);
        }
        copy_out(ret, &codec.decode(output, result?, &self.temp)?)?;
        self.native_delivery = Some(turn);
        Ok(0)
    }
}
