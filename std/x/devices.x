use std.media
use std.system

/// 用户态设备类别。
pub choice Kind {
    serial
    usb
    hid
    bluetooth
    camera
    printer
}

/// 当前宿主范围的设备引用。重新接入不能复用旧代。
pub record Device {
    kind: Kind
    token: Bytes
    generation: I64
}

/// 不接受空标识、过长标识或未定代际。
pub fn (d: Device) valid() -> Bool {
    return d.generation > 0 and d.token.len() > 0 and d.token.len() <= 256
}

/// 每次扫描与事件都使用同一条有序流。
pub record Inventory {
    sequence: I64
    awake: Bool
    devices: List[Device]
}

/// 事件缺口和恢复供电都需要重新扫描。
pub choice Notice {
    attached(device: Device)
    removed(device: Device)
    sleeping
    resumed
    overflow
}

/// 由提供方按授权过滤后编号。
pub record Event {
    sequence: I64
    notice: Notice
}

/// 确认整份清单无标识冲突。
pub fn (i: Inventory) valid() -> Bool {
    if i.sequence < 0 or i.devices.len() > 256 or (not i.awake and not i.devices.is_empty()) {
        return false
    }
    var known: List[Bytes] = []
    for device in i.devices {
        if not device.valid() or known.contains(device.token) {
            return false
        }
        known.push(device.token)
    }
    return true
}

/// 失败返回 none，调用方必须丢弃原视图。休眠时所有旧引用失效。
pub fn (i: Inventory) advance(event: Event) -> Option[Inventory] {
    if not i.valid() or not i.awake or i.sequence == 9223372036854775807 or event.sequence != i.sequence + 1 {
        return none
    }
    var updated = i
    set updated.sequence = event.sequence
    match event.notice {
        attached(d) => {
            updated.devices.push(d)
        }
        removed(d) => {
            if not i.devices.contains(d) {
                return none
            }
            set updated.devices = i.devices.filter(|item| item != d)
        }
        sleeping => {
            set updated.devices = []
            set updated.awake = false
        }
        _ => {
            return none
        }
    }
    if not updated.valid() {
        return none
    }
    return some(updated)
}

/// 电池千分比和外部供电均允许未知，不提供唤醒权限。
pub record Power {
    external: Option[Bool]
    battery_milli: Option[I64]
    saving: Option[Bool]
}

/// 电量必须在零到一千的闭区间内。
pub fn (p: Power) valid() -> Bool {
    const n = p.battery_milli.unwrap_or(0)
    return n >= 0 and n <= 1000
}

/// 只枚举已放行项，超时返回 none。
pub interface Discovery @1 {
    fn power() -> Result[Power, system.SystemErr]
    fn scan() -> Result[Inventory, system.SystemErr]
    fn next(sequence: I64, timeout_ms: I64) -> Result[Option[Event], system.SystemErr]
}

/// 具体端点、报告、特征值和串口帧格式由宿主固定。
pub choice Channel {
    serial(baud: I64)
    usb(pipe: I64)
    hid(report: I64)
    bluetooth(characteristic: I64)
}

/// 请求不能扩大由宿主限定的读写范围。
pub record Access {
    device: Device
    channel: Channel
    writable: Bool
    exclusive: Bool
    capacity: I64
}

/// 核对传输类型、编号和单次缓冲上限。
pub fn (a: Access) valid() -> Bool {
    if not a.device.valid() or a.capacity <= 0 or a.capacity > 1048576 {
        return false
    }
    const k = a.device.kind
    return match a.channel {
        serial(n) => k == Kind.serial and a.exclusive and n > 0 and n <= 4000000
        usb(n) => k == Kind.usb and n > 0 and n <= 255
        hid(n) => k == Kind.hid and n >= 0 and n <= 255
        bluetooth(n) => k == Kind.bluetooth and n > 0
    }
}

/// 空消息、等待到期和设备移除分别交付。
pub choice Read {
    data(value: Bytes)
    timeout
    detached
}

/// 只在取得资源的调用内使用。
pub distinct PortId = I64

/// 串口、USB、HID 和蓝牙的数据传输。短写返回实际字节数。
pub interface Ports @1 resource {
    fn open(request: Access) -> Result[PortId, system.SystemErr] uses fire
    fn read(id: PortId, timeout_ms: I64) -> Result[Read, system.SystemErr]
    fn write(id: PortId, data: Bytes, timeout_ms: I64) -> Result[I64, system.SystemErr] uses fire
    fn close(id: PortId)
}

/// 帧队列按包括行尾填充的总字节数限制。
pub record Capture {
    device: Device
    size: media.Extent
    depth: I64
    budget: media.Budget
}

/// 在启动采集前限定帧数、像素和内存。
pub fn (c: Capture) valid() -> Bool {
    return c.device.valid() and c.device.kind == Kind.camera and c.depth >= 1 and c.depth <= 8 and c.budget.fits(
        c.size,
    ) and c.size.width <= (
        (c.budget.max_bytes / c.depth)
        / 4
    ) / c.size.height
}

/// 每次打开独立编号，丢帧后序号允许跳跃。
pub record Frame {
    device: Device
    sequence: I64
    image: media.Raster
}

/// 只接受同一设备代、正确大小、严格更新的帧。
pub fn (c: Capture) accepts(frame: Frame, previous: I64) -> Bool {
    return c.valid() and frame.device == c.device and previous >= 0 and frame.sequence > previous and frame.image.size == c.size and frame.image.valid(
        c.budget,
    ) and frame.image.data.len() <= c.budget.max_bytes / c.depth
}

/// 采集资源不得保存在应用状态中。
pub distinct StreamId = I64

/// 采集需单独授权，超时不代表结束。
pub interface Camera @1 resource {
    fn open(request: Capture) -> Result[StreamId, system.SystemErr] uses fire
    fn next(id: StreamId, timeout_ms: I64) -> Result[Option[Frame], system.SystemErr]
    fn close(id: StreamId)
}

/// 已提交或取消请求均不能用来证明纸张是否已经输出。
pub choice PrintState {
    queued
    printing
    finished
    cancelled
    uncertain
}

/// 按目标设备与操作号查询，不因确认丢失而重发。
pub interface Printer @1 {
    fn submit(
        device: Device,
        operation: I64,
        page: media.PageView,
    ) -> Result[PrintState, system.SystemErr] uses fire
    fn status(device: Device, operation: I64) -> Result[PrintState, system.SystemErr]
    fn cancel(device: Device, operation: I64) -> Result[PrintState, system.SystemErr] uses fire
}
