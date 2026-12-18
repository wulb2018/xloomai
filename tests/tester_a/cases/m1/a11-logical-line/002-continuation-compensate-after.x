// case: 以 compensate 和 after 开头的行自动续接到上一逻辑行
// stage: syntax
// expect: ok
fn notify(addr: String, text: String) uses fire {
    fire send(to: addr, body: text)
        compensate recall(id: it)
        after quiet
}