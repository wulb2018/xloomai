use std.devices
use std.media
use std.system

/// 仅读取设备清单和电源，不打开设备。
strand Watcher @1 {
    need bus: devices.Discovery@1

    /// 一次观测。事件丢失或唤醒时重新扫描。
    tool poll() -> Result[Option[devices.Inventory], system.SystemErr] {
        const current = bus.scan()?
        if not current.valid() {
            return ok(none)
        }
        const event = bus.next(sequence: current.sequence, timeout_ms: 100)?
        match event {
            none => {
                return ok(some(current))
            }
            some(value) => {
                const updated = current.advance(value)
                if updated.is_some() {
                    return ok(updated)
                }
                const latest = bus.scan()?
                if latest.valid() and latest.sequence >= value.sequence and latest.sequence > current.sequence {
                    return ok(some(latest))
                }
                return ok(none)
            }
        }
    }

    /// 取一次电源观测。
    tool power() -> Result[Option[devices.Power], system.SystemErr] {
        const reading = bus.power()?
        if not reading.valid() {
            return ok(none)
        }
        return ok(some(reading))
    }
}

/// 串口、USB、HID 或蓝牙的单次受限读取。
strand Reader @1 {
    need ports: devices.Ports@1

    /// 只打开只读端点，结束时归还。
    /// request: 与放行端点一致的请求
    tool receive(
        request: devices.Access,
    ) -> Result[Option[devices.Read], system.SystemErr] uses fire {
        if not request.valid() or request.writable {
            return ok(none)
        }
        resource port = fire ports.open(request)?
            compensate none
        const result = ports.read(id: port, timeout_ms: 500)
        ports.close(port)
        const reply = result?
        match reply {
            data(chunk) => {
                if chunk.len() > request.capacity {
                    return ok(none)
                }
            }
            _ => {}
        }
        return ok(some(reply))
    }
}

/// 只取一个匹配设备和预算的帧。
strand Lens @1 {
    need camera: devices.Camera@1

    /// 启动一次，不自动改用其他摄像头。
    /// request: 设备与内存上限
    tool capture(
        request: devices.Capture,
    ) -> Result[Option[devices.Frame], system.SystemErr] uses fire {
        if not request.valid() {
            return ok(none)
        }
        resource stream = fire camera.open(request)?
            compensate none
        const result = camera.next(id: stream, timeout_ms: 500)
        camera.close(stream)
        const frame = result? else {
            return ok(none)
        }
        if not request.accepts(frame: frame, previous: 0) {
            return ok(none)
        }
        return ok(some(frame))
    }
}

/// 单页打印。状态不确定时只查回执。
strand Print @1 {
    need printer: devices.Printer@1

    /// 仅提交已核对的单页图像。
    /// target: 已经选定的打印机
    /// operation: 持久操作号
    /// image: 待打印的像素
    tool submit(
        target: devices.Device,
        operation: I64,
        image: media.Raster,
    ) -> Result[Option[devices.PrintState], system.SystemErr] uses fire {
        const budget = media.Budget { max_bytes: 16777216, max_pixels: 4194304, max_pages: 1 }
        if not target.valid() or target.kind != devices.Kind.printer or operation <= 0 or not image.valid(
            budget,
        ) {
            return ok(none)
        }
        const result = fire printer.submit(
            device: target,
            operation: operation,
            page: media.PageView.image(image),
        )?
            compensate none
        return ok(some(result))
    }

    /// 只查询，不重复打印。
    /// target: 原打印机
    /// operation: 原操作号
    tool query(
        target: devices.Device,
        operation: I64,
    ) -> Result[devices.PrintState, system.SystemErr] {
        return printer.status(device: target, operation: operation)
    }
}
