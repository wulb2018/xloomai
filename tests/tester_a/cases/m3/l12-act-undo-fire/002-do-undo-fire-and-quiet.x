// case: do..undo、fire..compensate（含捕获值）、after quiet 与 fire ?
// stage: lower
// expect: ok
choice SendErr {
    offline
}

/// 邮件接口。
interface Mailer @1 {
    fn send(to: String, body: String) -> Result[String, SendErr] uses fire
    fn recall(id: String) uses fire
    fn ping(tag: String) uses fire
}

/// 通知线。
strand Notifier @1 {
    need mail: Mailer@1

    fn record_on(msg: String) {
        log("on:\{msg}")
    }

    fn record_off(msg: String) {
        log("off:\{msg}")
    }

    weave {
        const label = "boot"
        do record_on(msg: label) undo record_off(msg: label)
    }

    /// 发送并支持静默后发送。
    tool notify(addr: String, text: String) -> Result[I64, SendErr] uses fire {
        fire mail.send(to: addr, body: text)?
            compensate mail.recall(id: it)
        fire mail.ping(tag: addr)
            compensate none
            after quiet
        return ok(1)
    }
}