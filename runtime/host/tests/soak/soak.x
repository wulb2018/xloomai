//! 长跑测试用的线（`tests/soak.rs`）。每个工具做 `n` 遍同一件事，做完什么也不该多占。
use std.fs
use std.json
use std.net
use std.process

/// 一件东西。
record Item {
    name: String
    tags: List[String]
}

/// 占地方用的文字。
fn long(i: I64) -> String {
    return "第 \{i} 份：0123456789012345678901234567890123456789"
}

/// 只在内存里做事。
strand Notes @1 {
    var line: String = ""
    var queue: List[String] = []
    var seen: Map[String, String] = Map.new()
    var nums: List[I64] = []
    var items: List[Item] = []
    var by: Map[I64, Item] = Map.new()
    var layers: List[String] = []
    var stay: Bool = false

    /// 换文字。
    /// n: 几遍
    tool lines(n: I64) {
        for i in 0..n {
            set line = copy(long(i))
        }
    }

    /// 放进去再拿出来。
    /// n: 几遍
    tool queued(n: I64) {
        for i in 0..n {
            queue.push(copy(long(i)))
            queue.remove(0)
        }
    }

    /// 盖掉同一个键。
    /// n: 几遍
    tool same_key(n: I64) {
        for i in 0..n {
            seen.insert(key: copy("键"), value: copy(long(i)))
        }
    }

    /// 换列表。
    /// n: 几遍
    tool lists(n: I64) {
        for i in 0..n {
            set nums = copy([i, i + 1, i + 2, i + 3])
        }
    }

    /// 只造临时的值，不存。
    /// n: 几遍
    tool temps(n: I64) -> I64 {
        var sum = 0
        for i in 0..n {
            const parts = long(i).split("：")
            set sum = sum + parts.len()
        }
        return sum
    }

    /// 编码再解码。
    /// n: 几遍
    tool coded(n: I64) -> I64 {
        var bad = 0
        for i in 0..n {
            const text = json.encode(Item { name: long(i), tags: ["甲", "乙"] })
            const back: Result[Item, json.JsonErr] = json.decode(text)
            if back.is_err() {
                set bad = bad + 1
            }
        }
        return bad
    }

    /// 一直增删，到被取消为止。
    tool churn() {
        var i = 0
        while i >= 0 {
            const t = long(i)
            items.push(copy(Item { name: t, tags: [t, t] }))
            by.insert(key: i % 61, value: copy(Item { name: t, tags: [t] }))
            if i % 3 == 0 {
                items.pop()
                by.remove(i % 7)
            }
            if items.len() > 100 {
                items.clear()
                by.clear()
            }
            set i = i + 1
        }
    }

    /// 留下的内容坏了几处。
    tool broken() -> I64 {
        var bad = 0
        for it in items {
            for t in it.tags {
                if t != it.name {
                    set bad = bad + 1
                }
            }
        }
        for k in by.keys() {
            const it = by.get(k) else {
                set bad = bad + 1
                continue
            }
            for t in it.tags {
                if t != it.name {
                    set bad = bad + 1
                }
            }
        }
        return bad
    }

    /// 加一层，可以撤掉。
    /// name: 名字
    act add_layer(name: String) -> I64 {
        forward {
            layers.push(copy(name))
            return layers.len() - 1
        }
        backward(index) {
            layers.remove(index)
        }
    }

    /// 做了又撤掉。
    /// n: 几遍
    tool undone(n: I64) -> I64 {
        for i in 0..n {
            trial {
                do add_layer(long(i))
                do add_layer(long(i + 1))
                require layers.is_empty()
            } otherwise {
                set line = copy(long(i))
            }
        }
        return layers.len()
    }

    /// 几件事同时做。
    /// n: 几遍
    tool together_all(n: I64) -> I64 {
        var sum = 0
        for i in 0..n {
            const r = together {
                a: temps(3)
                b: long(i)
                c: temps(4)
            }
            set sum = sum + r.a + r.b.len() + r.c
        }
        return sum
    }

    /// 到时限就停的等待。
    /// n: 几遍
    tool late(n: I64) -> I64 uses pay {
        var over = 0
        for i in 0..n {
            const r = pay slow(i) within 1ms
            if r.is_err() {
                set over = over + 1
            }
        }
        return over
    }

    fn slow(i: I64) -> String uses pay {
        const t = long(i)
        wait 1min
        return t
    }

    /// 一直不结束的工具，每 10 毫秒看一眼。
    tool resident() {
        set stay = true
        while stay {
            wait 10ms
        }
    }

    /// 让上面那个结束。
    tool leave() {
        set stay = false
    }
}

/// 连网络。
strand Web @1 {
    need web: net.Http@1

    /// 取回来，返回正文一共几个字节。
    /// url: 网址
    /// n: 几遍
    tool fetch(url: String, n: I64) -> Result[I64, net.NetErr] {
        var sum = 0
        for i in 0..n {
            const res = web.get("\{url}/\{i}")?
            set sum = sum + res.body.len()
        }
        return ok(sum)
    }
}

/// 读写文件。
strand Files @1 {
    need box: fs.Folder@1

    /// 写了再读，返回没成的次数。
    /// n: 几遍
    tool pass(n: I64) -> I64 uses fire {
        var bad = 0
        for i in 0..n {
            const path = "甲\{i % 20}.txt"
            const wrote = fire box.write(path: path, data: long(i).bytes())
                compensate none
            const more = fire box.append(path: path, data: long(i).bytes())
                compensate none
            const back = box.read_text(path).unwrap_or("")
            const all = box.list("")
            if wrote.is_err() or more.is_err() or all.is_err() or back != "\{long(i)}\{long(i)}" {
                set bad = bad + 1
            }
        }
        return bad
    }
}

/// 运行别的程序。
strand Runs @1 {
    need prog: process.Program@1

    /// 运行，返回没成的次数。
    /// n: 几遍
    tool pass(n: I64) -> I64 uses fire {
        var bad = 0
        for i in 0..n {
            const out = fire prog.run(process.Call.of(["--version"]))
                compensate none
            if not out.is_ok() {
                set bad = bad + 1
            }
        }
        return bad
    }
}

/// 换自己、被换掉、来来去去的线。
strand Leaf @1 {
    keep times: I64 = 0
    keep names: List[String] = []
    var now: String = ""

    weave {
        do mark(long(times))
    }

    /// 写上，拆出时擦掉。
    /// text: 内容
    act mark(text: String) {
        forward {
            set now = copy(text)
        }
        backward {
            set now = copy("")
        }
    }

    /// 记一次。
    tool count() -> I64 {
        set times = times + 1
        set names = copy([long(times)])
        return times
    }

    /// 换成镜像里的那一个。
    /// path: 镜像
    tool renew(path: String) -> Bool uses reweave {
        const r = reweave {
            replace self with path
        }
        return r.is_ok()
    }
}

/// 一直连着，边收边读。
strand Talk @1 {
    need live: net.Live@1
    need feed: net.Socket@1

    /// 收几件事就算一件，返回一共几件。有的收到完，有的提前关，有的不关就走。
    /// url: 网址
    /// n: 开几个连接
    tool listen(url: String, n: I64) -> Result[I64, net.NetErr] {
        var got = 0
        for i in 0..n {
            const s = live.open(net.Request.get(url))?
            var reader = net.EventReader.new()
            while true {
                match live.next(s.id)? {
                    none => {
                        break
                    }
                    some(part) => {
                        set got = got + reader.feed(part).len()
                    }
                }
                if i % 3 == 1 {
                    live.close(s.id)
                    break
                }
                if i % 3 == 2 {
                    break
                }
            }
        }
        return ok(got)
    }

    /// 发一条等一条，返回没有原样收回来的条数。
    /// url: 网址
    /// n: 开几个连接
    tool chat(url: String, n: I64) -> Result[I64, net.NetErr] uses fire {
        var bad = 0
        for i in 0..n {
            const id = fire feed.connect(net.Request.get(url))?
                compensate none
            for k in 0..10 {
                const said = long(k)
                fire feed.send(id: id, message: net.Message.text(body: said))?
                    compensate none
                const same = match feed.next(id)? {
                    some(net.Message.text(body)) => body == said
                    _ => false
                }
                if not same {
                    set bad = bad + 1
                }
            }
            if i % 2 == 0 {
                feed.close(id)
            }
        }
        return ok(bad)
    }
}

/// 几个插件都给的接口。
pub interface Part @1 {
    /// 名字。
    /// n: 第几次问
    fn name(n: I64) -> String
}

/// 装插件的应用。
strand App @1 {
    need parts: Part@1 many

    /// 装上。
    /// path: 镜像
    tool install(path: String) -> Bool uses reweave {
        const r = reweave {
            insert path
        }
        return r.is_ok()
    }

    /// 换成新版本。
    /// name: 全名
    /// path: 镜像
    tool renew(name: String, path: String) -> Bool uses reweave {
        const r = reweave {
            retire name
            insert path
        }
        return r.is_ok()
    }

    /// 拆掉。
    /// name: 全名
    tool remove(name: String) -> Bool uses reweave {
        const r = reweave {
            retire name
        }
        return r.is_ok()
    }

    /// 挨个问，返回问到几次。
    /// n: 几遍
    tool ask(n: I64) -> I64 {
        var got = 0
        for i in 0..n {
            for p in parts {
                if p.name(i).len() > 0 {
                    set got = got + 1
                }
            }
        }
        return got
    }

    /// 不停地问，不会返回。
    tool resident() -> Unit {
        var i = 0
        while true {
            var last = ""
            for p in parts {
                set last = p.name(i)
            }
            wait 1ms
            set i = i + last.len()
        }
    }
}

/// 一个插件，回答写死的话。
strand PlugA @1 {
    /// 几种里的一种。
    give part: Part@1 many

    keep asked: I64 = 0

    weave {
        provide part = self
    }

    fn name(n: I64) -> String {
        set asked = asked + 1
        return "甲"
    }
}

/// 一个插件，回答现拼的话。
strand PlugB @1 {
    /// 几种里的一种。
    give part: Part@1 many

    weave {
        provide part = self
    }

    fn name(n: I64) -> String {
        return "乙\{n}"
    }
}
