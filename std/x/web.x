use std.window
use std.system

/// 宿主从受信部署信息及实际主框架判定，网页不得指定。
pub choice Surface {
    application
    preview
    settings
    approval
    external
}

/// 每次打开或导航分配全新的文档身份。
pub record Document {
    id: window.WindowId
    generation: I64
}

/// 跨平台消息版本一。cancel 的编号指向被取消的原始请求。
pub record Message {
    version: I64
    document: Document
    number: I64
    action: String
    payload: String
    cancel: Bool
}

/// 路由元数据只从宿主取得。
pub record Source {
    document: Document
    surface: Surface
    main_frame: Bool
    active: Bool
    gesture: Bool
    allow_pick: Bool
}

/// 临时只读引用。token 不含路径，只由提供方签发和验证。
pub record FileRef {
    document: Document
    number: I64
    token: String
}

/// 应用可接受的操作。
pub choice Decision {
    denied
    submit(value: String)
    pick
    cancel
}

/// 同一文档同时只处理一个请求。
pub record Gate {
    document: Document
    last: I64
    busy: Bool
    picking: Bool
    revoked: Bool
}

/// 校验 JavaScript 安全整数。
fn positive(n: I64) -> Bool {
    return n > 0 and n <= 9007199254740991
}

/// 只为主框架的本地应用建立通道。
pub fn connect(source: Source) -> Option[Gate] {
    if not source.main_frame or not source.active or source.surface != Surface.application {
        return none
    }
    if not positive(source.document.id.value) or not positive(source.document.generation) {
        return none
    }
    return some(
        Gate { document: source.document, last: 0, busy: false, picking: false, revoked: false },
    )
}

fn (g: Gate) allows(source: Source) -> Bool {
    return not g.revoked and source.document == g.document and source.active and source.main_frame and source.surface == Surface.application
}

/// 拒绝跨文档请求、重放、未授权的选取和多余字段内容。
pub fn (var g: Gate) receive(source: Source, message: Message) -> Decision {
    if not g.allows(
        source,
    ) or message.document != g.document or message.version != 1 or not positive(
        message.number,
    ) {
        return Decision.denied
    }
    if message.cancel {
        if not g.busy or message.number != g.last or message.action != "cancel" or not message.payload.is_empty() {
            return Decision.denied
        }
        set g.busy = false
        set g.picking = false
        return Decision.cancel
    }
    if g.busy or message.number <= g.last {
        return Decision.denied
    }
    if message.action == "submit" {
        if message.payload.bytes().len() > 65536 or message.payload.trim().is_empty() {
            return Decision.denied
        }
        set g.picking = false
    } else if message.action == "pick" and message.payload.is_empty() and source.allow_pick and source.gesture {
        set g.picking = true
    } else {
        return Decision.denied
    }
    set g.busy = true
    set g.last = message.number
    if g.picking {
        return Decision.pick
    }
    return Decision.submit(message.payload)
}

/// 交付前重新核对文档与能力，答复至多消费一次。空引用允许用户取消。
pub fn (var g: Gate) finish(source: Source, number: I64, file: Option[FileRef]) -> Bool {
    if not g.busy or g.last != number or not g.allows(source) or (
        g.picking
        and not source.allow_pick
    ) {
        return false
    }
    match file {
        some(item) => {
            if not g.picking or item.document != g.document or item.number != number or item.token.trim().is_empty() or item.token.bytes().len() > 256 {
                return false
            }
        }
        none => {}
    }
    set g.busy = false
    set g.picking = false
    return true
}

/// 旧通道永不重新启用。
pub fn (var g: Gate) revoke() {
    set g.revoked = true
    set g.busy = false
    set g.picking = false
}

/// 宿主按来源附加元数据。授权变化和关闭不能由网页伪造。
pub choice Event {
    incoming(source: Source, message: Message)
    selected(source: Source, number: I64, file: Option[FileRef])
    detached(document: Document)
    refreshed(previous: Document, source: Source)
}

/// 返回给当前文档的有界结果。
pub record Reply {
    document: Document
    number: I64
    text: String
    file: Option[FileRef]
}

/// 只加载随包的本地应用入口。选择器异步完成。
pub interface Browser @1 {
    fn open(title: String, entry: String) -> Result[Source, system.SystemErr] uses fire
    fn next(timeout_ms: I64) -> Result[Option[Event], system.SystemErr]
    fn pick(document: Document, number: I64) -> Result[Unit, system.SystemErr] uses fire
    fn cancel(document: Document, number: I64) -> Result[Unit, system.SystemErr] uses fire
    fn deliver(reply: Reply) -> Result[Unit, system.SystemErr] uses fire
    fn close(document: Document) -> Result[Unit, system.SystemErr] uses fire
}
