//! 由嵌入者在编译时链接的同步提供方。接口声明与调用入口成对注册。
use super::*;

type Invoke = fn(usize, &[u8]) -> Result<Vec<u8>, String>;

/// 可信适配器。只接收宿主复制的值，不直接接触镜像的指针。
pub struct NativeAdapter {
    abi: Abi,
    invoke: Invoke,
    // 只缓存最后一次通过检查的调用方，不让旧镜像因放行而常驻。
    checked: Mutex<std::sync::Weak<Metadata>>,
}

impl NativeAdapter {
    /// 供生成代码使用。一个 XIR 库只声明一个本地 NativeApi@1。
    pub fn new(xir: &str, invoke: Invoke) -> Result<Self, String> {
        let (unit, errors) = x_xir::check(xir);
        if !errors.is_empty() {
            return Err(format!("原生接口声明无效：{errors:?}"));
        }
        let [iface] = unit.ifaces.as_slice() else {
            return Err("原生适配器需要一个接口".into());
        };
        if iface.major != 1
            || !iface.name.ends_with(".NativeApi")
            || iface.remote
            || iface.members.is_empty()
            || iface.members.iter().any(|m| !m.fire || m.pay || m.commutes)
        {
            return Err("需要本地 NativeApi@1 同步效应接口".into());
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
        if self.checked.lock().unwrap().as_ptr() == Arc::as_ptr(metadata) {
            return Ok(());
        }
        let (actual, errors) = x_xir::check(&metadata.info.types);
        if !errors.is_empty() {
            return Err("调用方类型表无效".into());
        }
        same_layout(&self.abi.0, iface, &actual.types, &[])?;
        *self.checked.lock().unwrap() = Arc::downgrade(metadata);
        Ok(())
    }
}

impl Runtime {
    /// 显式授权该线的指定依赖使用静态适配器。收回和排空沿用 revoke_local。
    pub fn allow_native(
        &self,
        strand: &str,
        key: &str,
        adapter: NativeAdapter,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline：不能放行原生适配器".into());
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
            return Err("原生授权无效".into());
        };
        let codec = &adapter.abi.1;
        let (input, output) = codec
            .calls
            .get(member)
            .filter(|_| !act)
            .ok_or("原生成员无效")?;
        let mem = guard::copy_in(args, input.size).ok_or("原生参数地址无效")?;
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
        let undo = self.undo;
        let invoke = adapter.invoke;
        let result = net::io()
            .spawn_blocking(move || {
                let _permit = permit;
                if turn.stop.stopped() || !turn.accepts(undo) {
                    return None;
                }
                Some((invoke(member, &data), turn))
            })
            .await
            .map_err(|e| format!("原生适配器退出：{e}"))?;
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
