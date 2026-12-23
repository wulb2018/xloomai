// std.net 的边收边读：`EventReader` 拆事件，`testing.FakeLive` 当假的连接（spec/net.md 第 5 节）。
use std.net
use std.testing
use std.time

/// 边收边显示的问答。
strand Chat @1 {
    need live: net.Live@1

    var shown: String = ""
    var steps: List[String] = []

    /// 问一句。回答一边来，一边放进 `shown`。
    /// body: 请求
    tool ask(body: String) -> Result[I64, net.NetErr] uses fire {
        const req = net.Request.post(
            url: "https://api.example.com/v1/chat",
            body: body,
            content_type: "application/json",
        )
        const s = fire live.open_send(req)?
            compensate none
        var reader = net.EventReader.new()
        var count = 0
        while true {
            match live.next(s.id)? {
                none => {
                    break
                }
                some(part) => {
                    for e in reader.feed(part) {
                        set shown = copy("\{shown}\{e.data}")
                        set count = count + 1
                    }
                    steps.push(copy(shown))
                }
            }
        }
        return ok(count)
    }

    /// 到现在为止的回答。
    tool so_far() -> String {
        return shown
    }

    /// 每收到一块以后的样子。
    tool history() -> List[String] {
        return steps
    }

    /// 读到第一块就不要了，再读一次。
    tool give_up() -> Result[String, net.NetErr] {
        const s = live.open(net.Request.get("https://api.example.com/feed"))?
        const first = live.next(s.id)?
        live.close(s.id)
        const size = match first {
            some(b) => b.len()
            none => 0
        }
        return match live.next(s.id) {
            err(net.NetErr.closed) => ok("关掉了，先收到 \{size} 个字节")
            _ => ok("还开着")
        }
    }

    /// 状态码和一个头部。
    tool look() -> Result[String, net.NetErr] {
        const s = live.open(net.Request.get("https://api.example.com/feed"))?
        const kind = s.header("Content-Type").unwrap_or("没有")
        return ok("\{s.status} \{s.is_ok()} \{kind}")
    }
}

/// 一次喂一块，收集所有事件，写成 `名字|内容|编号`。
fn events(parts: List[Bytes]) -> List[String] {
    var r = net.EventReader.new()
    var out: List[String] = []
    for p in parts {
        for e in r.feed(p) {
            out.push("\{e.name}|\{e.data}|\{e.id}")
        }
    }
    return out
}

fn whole(s: String) -> List[String] {
    return events([s.bytes()])
}

/// 每块只有一个字节。
fn by_byte(s: String) -> List[String] {
    return events(s.bytes().list().map(|b| Bytes.of([b])))
}

test "一个事件，名字、编号、几行内容" {
    expect whole("data: 你好\n\n") == ["message|你好|"]
    expect whole("event: add\nid: 7\ndata: a\ndata: b\n\n") == ["add|a\nb|7"]
    expect whole("data:没有空格\n\n") == ["message|没有空格|"]
    expect whole("data:  留一个空格\n\n") == ["message| 留一个空格|"]
}

test "编号留给后面的事件，名字不留" {
    expect whole("event: x\nid: 1\ndata: a\n\ndata: b\n\n") == ["x|a|1", "message|b|1"]
}

test "注释、不认识的、没有内容的不算事件" {
    expect whole(": 保持连接\n\nretry: 100\n\nevent: x\n\ndata: a\n\n") == ["message|a|"]
    expect whole("data\n\n") == ["message||"]
    expect whole("data: 没有写完") == []
}

test "三种换行，切在哪里都一样" {
    const all = "\u{feff}event: 加\r\ndata: 你好，世界\r\n\r\ndata: 二\r\rdata: 三\n\ndata: 四\n\r\n"
    const want = ["加|你好，世界|", "message|二|", "message|三|", "message|四|"]
    expect whole(all) == want
    expect by_byte(all) == want
    const b = all.bytes()
    for i in 0..b.len() {
        expect events([b.slice(start: 0, end: i), b.slice(start: i, end: b.len())]) == want
    }
}

test "很长的一行分成很多块" {
    var parts = ["data: ".bytes()]
    for i in 0..3000 {
        parts.push("第\{i}段，".bytes())
    }
    parts.push("\n\n".bytes())
    const out = events(parts)
    expect out.len() == 1
    expect out[0].starts_with("message|第0段，第1段，")
    expect out[0].ends_with("第2999段，|")
}

test "一块一块地显示" {
    const net_ = weave testing.FakeLive
    const chat = weave Chat
    net_.answer(part: "/chat", chunks: ["data: 你\n\nda", "ta: 好\n", "\ndata: 呀\n\n"])
    const r = fire chat.ask("{}")
        compensate none
    expect r == ok(3)
    expect chat.history() == ["你", "你", "你好呀"]
    expect net_.requests()[0].method == net.Method.post
}

test "断在一个汉字中间" {
    const net_ = weave testing.FakeLive
    const chat = weave Chat
    const b = "data: 你好\n\n".bytes()
    net_.answer_bytes(
        part: "",
        chunks: [b.slice(start: 0, end: 7), b.slice(start: 7, end: b.len())],
    )
    const r = fire chat.ask("{}")
        compensate none
    expect r == ok(1)
    expect chat.so_far() == "你好"
}

test "中途断开，已经收到的还在" {
    const net_ = weave testing.FakeLive
    const chat = weave Chat
    net_.break_off(part: "", chunks: ["data: 半\n\n"], why: net.NetErr.closed)
    const r = fire chat.ask("{}")
        compensate none
    expect r == err(net.NetErr.closed)
    expect chat.so_far() == "半"
}

test "没有准备的连不上，太慢的超时" {
    const net_ = weave testing.FakeLive
    const chat = weave Chat
    const a = fire chat.ask("{}")
        compensate none
    expect a == err(net.NetErr.refused)
    net_.answer(part: "", chunks: ["data: 慢\n\n"])
    net_.slow_down(31s)
    const begin = time.now()
    const b = fire chat.ask("{}")
        compensate none
    expect b == err(net.NetErr.timeout)
    expect time.since(begin) == 30s
}

test "关掉以后再读是 closed" {
    const net_ = weave testing.FakeLive
    const chat = weave Chat
    net_.answer(part: "", chunks: ["abc", "def"])
    expect chat.give_up() == ok("关掉了，先收到 3 个字节")
}

test "状态码和头部" {
    const net_ = weave testing.FakeLive
    const chat = weave Chat
    net_.answer_with(part: "", res: net.Response.empty(429))
    expect chat.look() == ok("429 false 没有")
    net_.answer(part: "", chunks: [])
    expect chat.look() == ok("200 true text/plain; charset=utf-8")
}
