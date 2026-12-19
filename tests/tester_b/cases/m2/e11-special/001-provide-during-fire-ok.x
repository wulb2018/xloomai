// case: provide、during 和 compensate 里的 it 都能解析
// stage: names
// expect: ok
/// 邮件服务。
interface Mail @1 {
    fn send(to: String, body: String) -> U64 uses fire
    fn recall(id: U64) uses fire
}

/// 会发邮件的助手。
strand Mailer @1 {
    need mail: Mail@1

    /// 发信服务。
    give outbox: Mail@1

    weave {
        provide outbox = self
    }

    during mail {
        log("已织入")
    }

    fn notify(addr: String, content: String) uses fire {
        fire mail.send(to: addr, body: content)
            compensate mail.recall(id: it)
    }
}
