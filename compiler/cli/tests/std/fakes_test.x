// std.testing 里现成的假文件夹、假程序、假网络（spec/testing.md 4.1）。
use std.fs
use std.net
use std.process
use std.testing
use std.time

/// 用一个文件夹的线。成员都原样交给它。
strand Uses @1 {
    need folder: fs.Folder@1

    /// 列出。
    /// path: 文件夹
    tool list(path: String) -> Result[List[String], fs.FsErr] {
        return ok(folder.list(path)?.map(|e| if_folder(e)))
    }

    /// 情况。
    /// path: 路径
    tool about(path: String) -> Result[fs.Entry, fs.FsErr] {
        return folder.about(path)
    }

    /// 读全文。
    /// path: 文件
    tool text_of(path: String) -> Result[String, fs.FsErr] {
        return folder.read_text(path)
    }

    /// 读一段。
    /// path: 文件
    /// start: 从哪里
    /// len: 多长
    tool part(path: String, start: I64, len: I64) -> Result[Bytes, fs.FsErr] {
        return folder.read(path: path, start: start, len: len)
    }

    /// 写。
    /// path: 文件
    /// body: 内容
    tool write(path: String, body: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire folder.write(path: path, data: body.bytes())
            compensate none
        return r
    }

    /// 接上。
    /// path: 文件
    /// body: 内容
    tool append(path: String, body: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire folder.append(path: path, data: body.bytes())
            compensate none
        return r
    }

    /// 新建文件夹。
    /// path: 文件夹
    tool make(path: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire folder.make_folder(path)
            compensate none
        return r
    }

    /// 移动。
    /// path: 从
    /// to: 到
    tool move(path: String, to: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire folder.rename(path: path, to: to)
            compensate none
        return r
    }

    /// 删掉。
    /// path: 路径
    tool drop(path: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire folder.remove(path)
            compensate none
        return r
    }

    /// 能不能写。
    tool can_write() -> Bool {
        return folder.can_write()
    }
}

/// 文件夹后面加一个 `/`。
fn if_folder(e: fs.Entry) -> String {
    if e.is_folder {
        return "\{e.path}/"
    }
    return "\{e.path} \{e.size}"
}

test "假文件夹：列出、读、情况" {
    const f = weave testing.FakeFolder
    const u = weave Uses
    f.put(path: "b.txt", body: "你好")
    f.put(path: "2025/海边.jpg", body: "12345")
    f.put(path: "2025/夏/x.jpg", body: "")
    expect u.list("") == ok(["2025/", "b.txt 6"])
    expect u.list("2025") == ok(["2025/夏/", "2025/海边.jpg 5"])
    expect u.list("b.txt") == err(fs.FsErr.wrong_kind("b.txt"))
    expect u.list("没有") == err(fs.FsErr.missing("没有"))
    expect u.text_of("b.txt") == ok("你好")
    expect u.text_of("2025") == err(fs.FsErr.wrong_kind("2025"))
    expect u.text_of("b.txt/x") == err(fs.FsErr.missing("b.txt/x"))
    expect u.about("2025/海边.jpg")?.name() == "海边.jpg"
    expect u.about("2025")?.is_folder
    expect u.about("")?.is_folder
    expect u.part(path: "2025/海边.jpg", start: 1, len: 3) == ok("234".bytes())
    expect u.part(path: "2025/海边.jpg", start: 4, len: 9) == ok("5".bytes())
    expect u.part(path: "2025/海边.jpg", start: 9, len: 9) == ok("".bytes())
    expect u.part(path: "b.txt", start: 0, len: 5_000_000) == err(fs.FsErr.too_large("b.txt"))
}

test "假文件夹：文字的开头和编码" {
    const f = weave testing.FakeFolder
    const u = weave Uses
    f.put(path: "bom.txt", body: "\u{feff}你好")
    f.put_bytes(path: "bad.txt", data: Bytes.of([255, 254]))
    expect u.text_of("bom.txt") == ok("你好")
    expect u.text_of("bad.txt") == err(fs.FsErr.not_text("bad.txt"))
}

test "假文件夹：写、接上、移动、删" {
    const f = weave testing.FakeFolder
    const u = weave Uses
    fire u.write(path: "a/b/c.txt", body: "1")?
        compensate none
    fire u.append(path: "a/b/c.txt", body: "2")?
        compensate none
    fire u.append(path: "a/d.txt", body: "3")?
        compensate none
    expect f.content("a/b/c.txt") == some("12")
    expect f.content("a/b") == none
    expect f.paths() == ["a/b/c.txt", "a/d.txt"]
    const onto = fire u.move(path: "a/d.txt", to: "a/b/c.txt")
        compensate none
    expect onto == err(fs.FsErr.exists("a/b/c.txt"))
    const inner = fire u.move(path: "a", to: "a/b/a")
        compensate none
    expect inner == err(fs.FsErr.bad_path("a/b/a"))
    fire u.move(path: "a", to: "新/位置")?
        compensate none
    expect f.paths() == ["新/位置/b/c.txt", "新/位置/d.txt"]
    expect u.list("新") == ok(["新/位置/"])
    const folder = fire u.write(path: "新/位置", body: "")
        compensate none
    expect folder == err(fs.FsErr.wrong_kind("新/位置"))
    const under = fire u.write(path: "新/位置/d.txt/x", body: "")
        compensate none
    expect under == err(fs.FsErr.wrong_kind("新/位置/d.txt/x"))
    fire u.drop("新/位置/b")?
        compensate none
    expect f.paths() == ["新/位置/d.txt"]
    const gone = fire u.drop("新/位置/b")
        compensate none
    expect gone == err(fs.FsErr.missing("新/位置/b"))
    fire u.make("空/的")?
        compensate none
    expect u.list("空") == ok(["空/的/"])
}

test "假文件夹：不能用的路径" {
    weave testing.FakeFolder
    const u = weave Uses
    for bad in [
        "/a",
        "a//b",
        "a/../b",
        ".",
        "a/",
        "a\\b",
        "C:/a",
        "a ",
        "a.",
        "con",
        "Nul.txt",
        "x/COM1.log",
        "a\nb",
    ] {
        expect u.text_of(bad) == err(fs.FsErr.bad_path(bad))
    }
    expect u.text_of("") == err(fs.FsErr.bad_path(""))
    expect u.text_of(".env") == err(fs.FsErr.denied(".env"))
    expect u.text_of("a/.git/config") == err(fs.FsErr.denied("a/.git/config"))
    expect u.text_of("com.txt") == err(fs.FsErr.missing("com.txt"))
    expect u.text_of("com10") == err(fs.FsErr.missing("com10"))
}

test "假文件夹：只读，下一次失败" {
    const f = weave testing.FakeFolder
    const u = weave Uses
    f.put(path: "a.txt", body: "1")
    f.fail_next(fs.FsErr.busy("a.txt"))
    expect u.text_of("a.txt") == err(fs.FsErr.busy("a.txt"))
    expect u.text_of("a.txt") == ok("1")
    expect u.can_write()
    f.read_only()
    expect not u.can_write()
    const r = fire u.write(path: "a.txt", body: "2")
        compensate none
    expect r == err(fs.FsErr.denied("a.txt"))
    expect f.content("a.txt") == some("1")
}

/// 运行一个程序的线。
strand Runs @1 {
    need program: process.Program@1

    /// 运行。
    /// args: 参数
    tool go(args: List[String]) -> Result[process.Output, process.ProcessErr] uses fire {
        const r = fire program.run(process.Call.of(args))
            compensate none
        return r
    }
}

test "假程序：按顺序给结果，记下参数" {
    const p = weave testing.FakeProgram
    const r = weave Runs
    p.answer("第一次")
    p.answer_failure(code: 2, message: "不行")
    p.fail_next(process.ProcessErr.timeout)
    const a = fire r.go(["log", "-5"])?
        compensate none
    expect a.is_ok()
    expect a.out == "第一次".bytes()
    const b = fire r.go([])?
        compensate none
    expect b.code == 2
    expect b.err == "不行".bytes()
    const c = fire r.go([])
        compensate none
    expect c == err(process.ProcessErr.timeout)
    const d = fire r.go([])
        compensate none
    expect d == err(process.ProcessErr.failed("the test has no result ready for run 4"))
    expect p.calls().len() == 4
    expect p.calls()[0].args == ["log", "-5"]
}

/// 联网的线。
strand Asks @1 {
    need http: net.Http@1

    /// 读。
    /// url: 网址
    tool get(url: String) -> Result[String, net.NetErr] {
        return ok(http.get(url)?.text())
    }

    /// 发。
    /// url: 网址
    /// body: 正文
    tool post(url: String, body: String) -> Result[U16, net.NetErr] uses fire {
        const req = net.Request.post(
            url: url,
            body: body,
            content_type: "text/plain",
        ).with_bearer("model")
        const res = fire http.send(req)?
            compensate none
        return ok(res.status)
    }

    /// 用 `read` 发 POST。
    tool wrong() -> Result[U16, net.NetErr] {
        return ok(
            http.read(net.Request.post(url: "https://a", body: "", content_type: "a"))?.status,
        )
    }
}

test "假网络：按网址回答，记下请求" {
    const h = weave testing.FakeHttp
    const a = weave Asks
    h.answer(part: "", res: net.Response.empty(404))
    h.answer(part: "/weather", res: net.Response.of_text("晴"))
    h.refuse(part: "/slow", why: net.NetErr.closed)
    expect a.get("https://x.com/weather?city=1") == ok("晴")
    expect a.get("https://x.com/slow") == err(net.NetErr.closed)
    const status = fire a.post(url: "https://x.com/send", body: "你好")
        compensate none
    expect status == ok(404)
    expect a.wrong() == err(net.NetErr.not_read)
    const seen = h.requests()
    expect seen.len() == 3
    expect seen[2].method == net.Method.post
    expect seen[2].text() == "你好"
    expect seen[2].header("authorization") == some("Bearer \u{1}model\u{1}")
}

test "假网络：没有准备的连不上，慢的会超时" {
    const h = weave testing.FakeHttp
    const a = weave Asks
    expect a.get("https://x.com") == err(net.NetErr.refused)
    h.answer(part: "x.com", res: net.Response.of_text("好"))
    h.slow_down(2s)
    const start = time.monotonic()
    expect a.get("https://x.com") == ok("好")
    expect time.monotonic() - start == 2s
    h.slow_down(1min)
    expect a.get("https://x.com") == err(net.NetErr.timeout)
    expect time.monotonic() - start == 32s
}
