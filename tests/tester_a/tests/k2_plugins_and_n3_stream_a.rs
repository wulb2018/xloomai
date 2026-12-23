//! K2 装插件/拆插件语言侧（PI1–PI8, PI10）与 N3 边收边读/WebSocket 语言侧（SL1–SL10）测试。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_k2n3_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn x_bin() -> PathBuf {
    let file = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let p = root.join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 x: {:?}", p);
    p
}

#[test]
fn k2_plugins_pi1_to_pi8_pi10() {
    let dir = temp_dir("k2");
    fs::write(dir.join("x.pack"), "pack k2app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.upgrade

/// 插件管理线。
strand Manager @1 {
    keep last: String @1 = ""

    /// PI1/PI2/PI6: insert 与 retire 混写、插值与变量、upgrade.inserted()。
    tool manage(path: String, old_name: String) -> Result[List[String], upgrade.Refused] uses reweave {
        const res = reweave {
            insert "\{path}"
            retire old_name
        }
        const done = res?
        const list = upgrade.inserted()
        log("\{done}")
        set last = copy(path)
        return ok(list)
    }

    /// 只有 retire，不触发 --allow-insert 提示。
    tool only_retire(name: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            retire name
        }
    }

    /// PI6: 普通工具不用 uses reweave 也能调 upgrade.inserted()。
    tool list_inserted() -> List[String] {
        return upgrade.inserted()
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("k2_test.x"),
        r#"test "PI6 upgrade.inserted() is empty in x test" {
    const m = weave Manager
    expect m.list_inserted().len() == 0
}
"#,
    )
    .unwrap();

    // PI1: x fmt --check / x check / x test
    let r_chk = Command::new(x_bin()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        r_chk.status.code(),
        Some(0),
        "PI1 check 失败:\n{}\n{}",
        String::from_utf8_lossy(&r_chk.stdout),
        String::from_utf8_lossy(&r_chk.stderr)
    );
    let r_tst = Command::new(x_bin()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        r_tst.status.code(),
        Some(0),
        "PI6 test 失败:\n{}\n{}",
        String::from_utf8_lossy(&r_tst.stdout),
        String::from_utf8_lossy(&r_tst.stderr)
    );

    // PI7 & PI8: x lower 产出 host.plug 并通过 x xir 往返；--xir 0.1 报 X1101
    let out02 = dir.join("out02");
    let r_l02 = Command::new(x_bin())
        .args(["lower", dir.to_str().unwrap(), "--out", out02.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_l02.status.code(), Some(0), "PI7 lower 0.2 失败");
    let xir_txt = fs::read_to_string(out02.join("k2app.Manager.xir")).unwrap();
    assert!(xir_txt.contains("host.plug"), "PI7 XIR 应含 host.plug:\n{xir_txt}");
    assert!(xir_txt.contains("host.inserted"), "PI6 XIR 应含 host.inserted:\n{xir_txt}");
    let (u, d) = x_xir::check(&xir_txt);
    assert!(d.is_empty(), "PI8 XIR 校验应无错: {d:?}");
    let printed = x_xir::print(&u);
    assert!(x_xir::check(&printed).1.is_empty(), "PI8 打印往返应无错");
    let as01 = xir_txt.replace("xir 0.2", "xir 0.1");
    assert!(
        x_xir::check(&as01).1.iter().any(|e| e.code == "X1013"),
        "PI8 xir 0.1 写 host.plug 应报 X1013"
    );

    let out01 = dir.join("out01");
    let r_l01 = Command::new(x_bin())
        .args(["lower", "--xir", "0.1", dir.to_str().unwrap(), "--out", out01.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r_l01.status.code(), Some(0));
    let o01 = format!(
        "{}{}",
        String::from_utf8_lossy(&r_l01.stdout),
        String::from_utf8_lossy(&r_l01.stderr)
    );
    assert!(o01.contains("X1101"), "PI7 --xir 0.1 应报 X1101:\n{o01}");

    // PI1/PI2/PI3/PI4 负例诊断（各自独立临时目录，避免与 x.pack 同包）
    let expect_code = |tag: &str, code: &str, src: &str| {
        let sub = temp_dir(tag);
        let f = sub.join(format!("{tag}.x"));
        fs::write(&f, src).unwrap();
        let res = Command::new(x_bin()).args(["check", f.to_str().unwrap()]).output().unwrap();
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr)
        );
        let _ = fs::remove_dir_all(&sub);
        assert!(msg.contains(code), "{tag}: 期望 {code}，实际:\n{msg}");
    };
    // PI1 不处理结果报 X0353
    expect_code(
        "pi1_unused",
        "X0353",
        "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        reweave {\n            insert \"a.xs\"\n        }\n    }\n}\n",
    );
    // PI2 非 String 报 X0320
    expect_code(
        "pi2_int",
        "X0320",
        "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        const r = reweave {\n            insert 123\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    );
    // PI3 与 replace 混写报 X0032
    expect_code(
        "pi3_mix",
        "X0032",
        "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        const r = reweave {\n            insert \"a.xs\"\n            replace self with \"b.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    );
    // PI3 空块报 X0020
    expect_code(
        "pi3_empty",
        "X0020",
        "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        const r = reweave {\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    );
    // PI4 漏 uses reweave 报 X0441；织入体里报 X0442；顶层函数报 X0170
    expect_code(
        "pi4_no_uses",
        "X0441",
        "/// s\nstrand S @1 {\n    /// t\n    tool t() {\n        const r = reweave {\n            insert \"a.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    );
    expect_code(
        "pi4_in_weave",
        "X0442",
        "/// s\nstrand S @1 {\n    weave {\n        const r = reweave {\n            insert \"a.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    );
    expect_code(
        "pi4_top_fn",
        "X0170",
        "fn f() uses reweave {\n    const r = reweave {\n        insert \"a.xs\"\n    }\n    log(\"\\{r}\")\n}\n",
    );

    // PI10: x run --allow-insert 缺值退出码 2
    let r_bad_opt = Command::new(x_bin())
        .args(["run", dir.to_str().unwrap(), "--allow-insert"])
        .output()
        .unwrap();
    assert_eq!(r_bad_opt.status.code(), Some(2), "PI10 --allow-insert 缺值应退出 2");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn n3_stream_sl1_to_sl10() {
    let dir = temp_dir("n3");

    // SL1: 缺少 allow net 时，need net.Live / net.Socket 报 X0480 且写出实际接口名
    let no_perm = dir.join("no_perm");
    fs::create_dir_all(&no_perm).unwrap();
    fs::write(no_perm.join("x.pack"), "pack n3noperm @1.0.0\n").unwrap();
    fs::write(
        no_perm.join("main.x"),
        r#"use std.net

/// 无权限测试线。
strand NoPerm @1 {
    need live: net.Live@1
    need sock: net.Socket@1

    /// 空。
    tool noop() -> I64 {
        return 0
    }
}
"#,
    )
    .unwrap();
    let r_np = Command::new(x_bin()).args(["check", no_perm.to_str().unwrap()]).output().unwrap();
    assert_ne!(r_np.status.code(), Some(0));
    let np_out = format!(
        "{}{}",
        String::from_utf8_lossy(&r_np.stdout),
        String::from_utf8_lossy(&r_np.stderr)
    );
    assert!(
        np_out.contains("X0480") && np_out.contains("net.Live") && np_out.contains("net.Socket"),
        "SL1 应报 X0480 并分别指出 net.Live 和 net.Socket:\n{np_out}"
    );

    // SL2/SL3/SL5-SL9: 合法包 + EventReader + FakeLive + 自定义 Socket 假线
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        "pack n3ok @1.0.0\nallow net \"stream.example.com:443\"\nallow key \"api\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net

/// 流式客户端。
strand Streamer @1 {
    need live: net.Live@1

    /// 读取所有 SSE 事件数据。
    tool read_all(url: String) -> Result[List[String], net.NetErr] {
        const opened = live.open(net.Request.get(url))?
        var reader = net.EventReader.new()
        var out: List[String] = []
        while true {
            const chunk = live.next(opened.id)?
            match chunk {
                none => {
                    break
                }
                some(bs) => {
                    const evs = reader.feed(bs)
                    for e in evs {
                        out.push("\{e.name}:\{e.data}:\{e.id}")
                    }
                }
            }
        }
        live.close(opened.id)
        return ok(out)
    }
}

/// WebSocket 客户端（SL9）。
strand WsCli @1 {
    need sock: net.Socket@1

    /// 连接、发消息、收消息、关闭。
    tool ping(url: String) -> Result[String, net.NetErr] uses fire {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        fire sock.send(id: id, message: net.Message.text("hi"))?
            compensate none
        const m = sock.next(id)?
        sock.close(id)
        return match m {
            some(net.Message.text(s)) => ok(s)
            _ => ok("other")
        }
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("n3_test.x"),
        r#"use std.net
use std.testing

/// 自定义 Socket 假线（SL9）。
strand FakeSock @1 {
    /// 提供 Socket。
    give sock: net.Socket@1

    weave {
        provide sock = self
    }

    fn connect(req: net.Request) -> Result[net.SocketId, net.NetErr] uses fire {
        log(req.url)
        return ok(net.SocketId(1))
    }

    fn next(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] {
        log("\{id.value}")
        return ok(some(net.Message.text("pong")))
    }

    fn send(id: net.SocketId, message: net.Message) -> Result[Unit, net.NetErr] uses fire {
        log("\{id.value}")
        return ok(())
    }

    fn close(id: net.SocketId) {
        log("\{id.value}")
    }
}

test "SL5-SL8: EventReader CRLF/UTF-8 split/comments/BOM & FakeLive" {
    const fl = weave testing.FakeLive
    const s = weave Streamer
    // 分块包含 BOM、\r\n 被切开、中文汉字被切开、注释、多行 data、默认 event、留存 id
    const raw = "\u{feff}: comment\r\nid: 7\r\nevent: ping\r\ndata: 你好\r\ndata: 世界\r\n\r\ndata: second\r\n\r\ndata: incomplete".bytes()
    // 切成小块（包含拆开中文和 \r\n）
    fl.answer_bytes(
        part: "stream.example.com",
        chunks: [
            raw.slice(start: 0, end: 18),
            raw.slice(start: 18, end: 36),
            raw.slice(start: 36, end: raw.len()),
        ],
    )
    const evs = s.read_all("https://stream.example.com/sse")?
    expect evs.len() == 2
    expect evs[0] == "ping:你好\n世界:7"
    expect evs[1] == "message:second:7"
    expect fl.requests().len() == 1
}

test "SL9: Socket custom fake strand" {
    weave FakeSock
    const cli = weave WsCli
    const got = fire cli.ping("wss://stream.example.com/ws")?
        compensate none
    expect got == "pong"
}
"#,
    )
    .unwrap();

    // SL2 & SL3: x lower 检查 net 和 key 头
    let out = dir.join("out");
    let rl = Command::new(x_bin())
        .args(["lower", pkg.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        rl.status.code(),
        Some(0),
        "SL2 lower 失败:\n{}\n{}",
        String::from_utf8_lossy(&rl.stdout),
        String::from_utf8_lossy(&rl.stderr)
    );
    let live_xir = fs::read_to_string(out.join("n3ok.Streamer.xir")).unwrap();
    assert!(
        live_xir.contains("net \"stream.example.com:443\"") && live_xir.contains("key \"api\""),
        "SL2 Live 线应带 net 和 key 头:\n{live_xir}"
    );
    let (u, d) = x_xir::check(&live_xir);
    assert!(d.is_empty(), "SL3 Live XIR 校验应通过: {d:?}");
    assert!(x_xir::check(&x_xir::print(&u)).1.is_empty());

    // SL5-SL9: x test
    let rt = Command::new(x_bin()).args(["test", pkg.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "SL5-SL9 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // SL10: LiveId 与 SocketId / I64 不能混用（X0320）
    let mix = dir.join("mix_ids.x");
    fs::write(
        &mix,
        "use std.net\nfn bad(a: net.LiveId) -> net.SocketId {\n    return a\n}\n",
    )
    .unwrap();
    let rm = Command::new(x_bin()).args(["check", mix.to_str().unwrap()]).output().unwrap();
    let om = format!("{}{}", String::from_utf8_lossy(&rm.stdout), String::from_utf8_lossy(&rm.stderr));
    assert!(om.contains("X0320"), "SL10 LiveId/SocketId 混用应报 X0320:\n{om}");

    let _ = fs::remove_dir_all(&dir);
}
