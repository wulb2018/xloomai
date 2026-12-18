// 变量、控制流、字符串、lambda、效应语句。
use std.text
use std.collections as coll

fn counting(items: List[Item], paused: Bool) {
    const name = "relight"
    var count: I64 = 0
    set count = count + 1
    if count > 10 and not paused {
        log("太多了")
    } else if count == 0 {
        log("还没开始")
    } else {
        log("还好")
    }
    for item in items {
        log(item.name)
    }
    var i = 0
    while i < 10 {
        set i = i + 1
        if i == 5 {
            continue
        }
        if i >= 8 and count != 0 and not paused {
            break
        }
    }
    for k in 0..10 {
        log("\{k}")
    }
}

fn strings() -> String {
    const name: String = "relight"
    const greeting = "你好，\{name}"
    const parts = "a,b,c".split(sep: ",")
    const joined = text.join(parts: parts, sep: "-")
    const c: Char = 'x'
    const newline: Char = '\n'
    const escaped = "tab\there \u{1F600} \"quoted\" \\ back"
    const query =
        \\SELECT name
        \\FROM users
        \\WHERE active = 1
    const doubled = parts.map(|p| "\{p}\{p}")
    const pair = coll.pair(left: -1, right: 0xff + 0b1010)
    return greeting
}

/// 会发邮件、会调用模型的助手。
strand Mailer @1 {
    need mail: Mail@1
    need model: Model@1

    weave {
        log("mailer 已织入")
    }

    fn notify(addr: String, text: String) uses fire {
        fire mail.send(to: addr, body: text)
            compensate mail.recall(id: it)
            after quiet
    }

    fn summarize(q: String) -> Result[String, AskErr] uses pay {
        const answer = pay model.ask(prompt: q) within 2000tok, 8s
        wait 1.5s
        return answer
    }

    fn upgrade() {
        reweave {
            replace counter with "counter_v3.xs"
            replace bumper with "bumper_v3.xs"
            retire old_logger
            insert "metrics.xs"
        }
    }
}
