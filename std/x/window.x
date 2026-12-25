// std.window 只描述平台中立的消息，无浏览器和原生句柄。
use std.system

/// 每次打开由提供方分配新的编号。
pub distinct WindowId = I64

/// 逻辑尺寸和每千份缩放比例。
pub record Size {
    width: I64
    height: I64
    scale: I64
}

/// 输入与窗口生命周期事件，文本只从 commit 提交。
pub choice Input {
    resized(size: Size)
    focus(active: Bool)
    key(name: String, down: Bool, repeated: Bool)
    pointer(x: I64, y: I64, primary: Bool)
    composing(value: String)
    commit(value: String)
    close_requested
    closed
}

/// 同一实例、同一次打开的递增序号。
pub record Message {
    id: WindowId
    sequence: I64
    input: Input
}

/// 只读文本预览，正文没有脚本或导航语义。
pub record TextFrame {
    id: WindowId
    revision: I64
    body: String
}

/// 先行小窗提供方。窗口创建、显示预览、关闭须经过 fire。
pub interface Desktop @1 {
    fn open(title: String, size: Size) -> Result[WindowId, system.SystemErr] uses fire
    fn next(id: WindowId) -> Result[Option[Message], system.SystemErr]
    fn present(frame: TextFrame) -> Result[Unit, system.SystemErr] uses fire
    fn close(id: WindowId) -> Result[Unit, system.SystemErr] uses fire
}

/// 限定逻辑尺寸和缩放比例，转换到物理像素前先验证。
pub fn (size: Size) valid() -> Bool {
    return size.width >= 1 and size.width <= 16384 and size.height >= 1 and size.height <= 16384 and size.scale >= 250 and size.scale <= 8000
}

/// 小窗的本地消息状态。composition 仅供显示。
pub record View {
    id: WindowId
    size: Size
    sequence: I64
    focused: Bool
    composition: String
    closing: Bool
    closed: Bool
}

/// 消息引起的应用动作。
pub choice Action {
    ignored
    changed
    submit(value: String)
    request_close
    ended
}

/// 只接受正编号和有效尺寸。
pub fn begin(id: WindowId, size: Size) -> Option[View] {
    if id.value <= 0 or not size.valid() {
        return none
    }
    return some(
        View {
            id: id,
            size: size,
            sequence: 0,
            focused: false,
            composition: "",
            closing: false,
            closed: false,
        },
    )
}

/// 应用一条输入，丢弃迟到消息，关闭过程中只接受最终确认。
pub fn (var v: View) receive(message: Message) -> Action {
    if v.closed or v.id != message.id or message.sequence <= v.sequence {
        return Action.ignored
    }
    if v.closing and message.input != Input.closed {
        return Action.ignored
    }
    set v.sequence = message.sequence
    match message.input {
        resized(size) => {
            if not size.valid() {
                return Action.ignored
            }
            set v.size = size
        }
        focus(active) => {
            set v.focused = active
            if not active {
                set v.composition = ""
            }
        }
        composing(value) => {
            if not v.focused {
                return Action.ignored
            }
            set v.composition = value
        }
        commit(value) => {
            if not v.focused {
                return Action.ignored
            }
            set v.composition = ""
            return Action.submit(value)
        }
        close_requested => {
            set v.composition = ""
            set v.focused = false
            set v.closing = true
            return Action.request_close
        }
        closed => {
            set v.composition = ""
            set v.focused = false
            set v.closing = false
            set v.closed = true
            return Action.ended
        }
        key(_, _, _) => {
            if not v.focused {
                return Action.ignored
            }
        }
        pointer(_, _, _) => {}
    }
    return Action.changed
}

/// 同一窗口只接受更新的有界预览。调用者保存上次成功显示的版本。
pub fn (frame: TextFrame) accepts(id: WindowId, previous: I64) -> Bool {
    if id.value <= 0 or frame.id != id or previous < 0 or frame.revision <= previous {
        return false
    }
    return frame.body.bytes().len() <= 1048576
}
