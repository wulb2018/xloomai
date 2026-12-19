// case: provide 后面不是本线的 give
// stage: names
// expect: error X0170 @ 17
/// 邮件服务。
interface Mail @1 {
    fn send(to: String) -> U64
}

/// 助手。
strand Mailer @1 {
    need mail: Mail@1

    /// 发信服务。
    give outbox: Mail@1

    weave {
        provide mail = self
    }
}
