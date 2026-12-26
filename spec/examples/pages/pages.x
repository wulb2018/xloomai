use std.web
use std.system

/// 同一入口，两份隔离的文档状态。
strand Pages @1 {
    need browser: web.Browser@1
    var left: Option[web.Gate] = none
    var right: Option[web.Gate] = none

    fn save(second: Bool, value: Option[web.Gate]) {
        if second {
            set right = copy(value)
        } else {
            set left = copy(value)
        }
    }

    /// 打开本地应用。
    /// second: 选择第二个位置
    tool open(second: Bool) -> Result[Bool, system.SystemErr] uses fire {
        if (second and right.is_some()) or (not second and left.is_some()) {
            return ok(false)
        }
        const title = match second {
            true => "X · 右"
            false => "X · 左"
        }
        const source = fire browser.open(title: title, entry: "index.html")?
            compensate none
        const gate = web.connect(source) else {
            fire browser.close(source.document)?
                compensate none
            return ok(false)
        }
        save(second: second, value: some(gate))
        return ok(true)
    }

    /// 每次分派一个事件，最后一个窗口关闭后停止。
    tool step() -> Result[Bool, system.SystemErr] uses fire {
        if left.is_none() and right.is_none() {
            return ok(false)
        }
        const event = browser.next(16)? else {
            return ok(true)
        }
        for second in [false, true] {
            const position = match second {
                true => right
                false => left
            }
            const prior = position else {
                continue
            }
            var gate = prior
            const doc = gate.document
            match event {
                detached(old) => {
                    if old != doc {
                        continue
                    }
                    save(second: second, value: none)
                }
                refreshed(old, source) => {
                    if old != doc {
                        continue
                    }
                    save(second: second, value: none)
                    if source.document.id == old.id and source.document.generation > old.generation {
                        save(second: second, value: web.connect(source))
                    }
                }
                incoming(source, msg) => {
                    if source.document != doc {
                        continue
                    }
                    const action = gate.receive(source: source, message: msg)
                    const n = msg.number
                    match action {
                        denied => {}
                        pick => {
                            save(second: second, value: some(gate))
                            fire browser.pick(document: doc, number: n)?
                                compensate none
                        }
                        cancel => {
                            save(second: second, value: some(gate))
                            fire browser.cancel(document: doc, number: n)?
                                compensate none
                        }
                        submit(body) => {
                            if gate.finish(source: source, number: n, file: none) {
                                save(second: second, value: some(gate))
                                fire browser.deliver(
                                    web.Reply { document: doc, number: n, text: body, file: none },
                                )?
                                    compensate none
                            }
                        }
                    }
                }
                selected(source, n, file) => {
                    if source.document != doc {
                        continue
                    }
                    if gate.picking and gate.finish(source: source, number: n, file: file) {
                        save(second: second, value: some(gate))
                        const label = match file {
                            some(_) => "已选择文件"
                            none => "未选择文件"
                        }
                        fire browser.deliver(
                            web.Reply { document: doc, number: n, text: label, file: file },
                        )?
                            compensate none
                    }
                }
            }
            break
        }
        return ok(left.is_some() or right.is_some())
    }
}
