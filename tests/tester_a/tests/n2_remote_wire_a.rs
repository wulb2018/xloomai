//! N2 传输、代理与编解码测试：NR1–NR4。
#![cfg(target_arch = "x86_64")]

use serde_json::json;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener as StdTcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use x_agent::{Response, Tools};
use x_remote::{Client, ClientSecurity, Interface, ServerSecurity, accept};
use x_runtime::{Runtime, State};
use x_xir::wire::Decl;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_nr_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
        .output()
        .expect("run x build");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

fn free_loopback_port() -> u16 {
    let l = StdTcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn unwrap_val(r: Response<'_>) -> serde_json::Value {
    match r {
        Response::Value(v) => v,
        Response::Draft(_) => panic!("unexpected Draft"),
    }
}

fn rt_tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
}

// --- NR1: acme_search 双 xhost 进程、普通非 remote 接口拒绝、虚拟宿主拒绝联网 ---

#[test]
fn n2_nr1_acme_search_two_xhost_and_rejections() {
    let dir = temp_dir("nr1");
    let acme = workspace_root()
        .join("spec")
        .join("examples")
        .join("acme_search");
    let out = dir.join("acme_out");
    build_x(&acme, &out);

    let index_xs = out.join("acme_search.Index.xs");
    let ask_xs = out.join("acme_search.Ask.xs");
    assert!(index_xs.exists() && ask_xs.exists());

    // 1. 本机对照结果
    let xhost = bin_path("xhost");
    let local_out = Command::new(&xhost)
        .arg(&index_xs)
        .arg(&ask_xs)
        .args([
            "--call-json",
            r#"2.find={"text":"猫"}"#,
            "--call-json",
            r#"2.find={"text":"鲸鱼"}"#,
            "--call-json",
            r#"2.find={"text":"*"}"#,
        ])
        .output()
        .expect("local xhost");
    assert_eq!(
        local_out.status.code(),
        Some(0),
        "local xhost 失败:\n{}",
        String::from_utf8_lossy(&local_out.stderr)
    );
    let local_stdout = String::from_utf8_lossy(&local_out.stdout);

    // 2. 两个独立 xhost 进程经 loopback 远程调用，连续查命中、空结果、bad_query
    let port = free_loopback_port();
    let addr_str = format!("127.0.0.1:{port}");
    let mut server = Command::new(&xhost)
        .arg("--rpc-loopback")
        .arg(&index_xs)
        .args([
            "--rpc-export",
            &format!("1.search={addr_str}"),
            "--serve-ms",
            "15000",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn server xhost");

    // 等待服务端监听就绪
    let mut ready = false;
    for _ in 0..50 {
        if std::net::TcpStream::connect(&addr_str).is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "server xhost 未在 {addr_str} 监听");

    let client_out = Command::new(&xhost)
        .arg("--rpc-loopback")
        .arg(&ask_xs)
        .args([
            "--rpc-connect",
            &format!("1.search={addr_str}"),
            "--call-json",
            r#"1.find={"text":"猫"}"#,
            "--call-json",
            r#"1.find={"text":"鲸鱼"}"#,
            "--call-json",
            r#"1.find={"text":"*"}"#,
        ])
        .output()
        .expect("client xhost");
    let _ = server.kill();
    let _ = server.wait();

    assert_eq!(
        client_out.status.code(),
        Some(0),
        "client xhost 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&client_out.stdout),
        String::from_utf8_lossy(&client_out.stderr)
    );
    let remote_stdout = String::from_utf8_lossy(&client_out.stdout);
    // 核对命中、空结果与 bad_query 与本机一致
    assert!(remote_stdout.contains("猫的习性") && local_stdout.contains("猫的习性"));
    assert!(remote_stdout.contains("怎样养猫") && local_stdout.contains("怎样养猫"));
    assert!(remote_stdout.contains("bad_query") && local_stdout.contains("bad_query"));
    assert!(remote_stdout.contains("\"ok\":\"\"") && local_stdout.contains("\"ok\":\"\""));

    // 3. 普通非 remote 接口不能导出或代理
    let loc_pkg = dir.join("loc_pkg");
    fs::create_dir_all(&loc_pkg).unwrap();
    fs::write(loc_pkg.join("x.pack"), "pack locpkg @1.0.0\n").unwrap();
    fs::write(
        loc_pkg.join("main.x"),
        r#"/// 普通接口。
pub interface Plain @1 {
    /// 方法。
    fn ping() -> I64
}
/// 提供方。
strand P @1 {
    /// 提供。
    give p: Plain@1
    weave {
        provide p = self
    }
    fn ping() -> I64 {
        return 1
    }
}
/// 消费方。
strand C @1 {
    need p: Plain@1
    /// 工具。
    tool run() -> I64 {
        return p.ping()
    }
}
"#,
    )
    .unwrap();
    let loc_out = dir.join("loc_out");
    build_x(&loc_pkg, &loc_out);
    let rt = Arc::new(Runtime::new().unwrap());
    let pid = rt.weave(&loc_out.join("locpkg.P.xs")).unwrap();
    let cid = rt.weave(&loc_out.join("locpkg.C.xs")).unwrap();
    let lo_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    assert!(
        rt.export_remote(pid, "p", lo_addr, ServerSecurity::Loopback)
            .is_err(),
        "非 remote 接口不得导出"
    );
    assert!(
        rt.connect_remote(cid, "p", lo_addr, ClientSecurity::Loopback)
            .is_err(),
        "非 remote 接口不得建立代理"
    );
    rt.unweave_all();

    // 4. 虚拟宿主拒绝导出与连接
    let vrt = Arc::new(Runtime::for_test().unwrap());
    let vid = vrt.weave(&index_xs).unwrap();
    let vcid = vrt.weave(&ask_xs).unwrap();
    assert!(
        vrt.export_remote(vid, "search", lo_addr, ServerSecurity::Loopback)
            .is_err(),
        "虚拟宿主应拒绝 export_remote"
    );
    assert!(
        vrt.connect_remote(vcid, "search", lo_addr, ClientSecurity::Loopback)
            .is_err(),
        "虚拟宿主应拒绝 connect_remote"
    );
    vrt.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}

// --- NR2: search_decl.xir 逐字节对照 4.1 示例 + 全部类型编码往返 ---

#[test]
fn n2_nr2_exact_wire_bytes_and_all_types_roundtrip() {
    let dir = temp_dir("nr2");
    let acme = workspace_root()
        .join("spec")
        .join("examples")
        .join("acme_search");
    let out = dir.join("acme_out");
    build_x(&acme, &out);
    let index_xs = out.join("acme_search.Index.xs");
    let ask_xs = out.join("acme_search.Ask.xs");

    let decl_text = fs::read_to_string(
        workspace_root()
            .join("spec")
            .join("xir-examples")
            .join("search_decl.xir"),
    )
    .unwrap();
    let decl = Decl::parse(&decl_text).unwrap();
    let iface = Interface::new(decl).unwrap();

    // 1. 方向 A：用 x_remote::Client 发 4.1 精确字节给真实 Index 服务端，检查返回字节
    let rt = Arc::new(Runtime::new().unwrap());
    let idx_id = rt.weave(&index_xs).unwrap();
    let srv = rt
        .export_remote(
            idx_id,
            "search",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();
    let addr = srv.addr;

    let trt = rt_tokio();
    trt.block_on(async {
        let client = Client::connect(addr, &ClientSecurity::Loopback, &iface)
            .await
            .expect("Client::connect");

        // 4.1 精确参数字节: query(text: "猫", limit: 10)
        let args_cat: Vec<u8> = vec![0x03, 0x00, 0x00, 0x00, 0xe7, 0x8c, 0xab, 0x0a];
        let res = client.call(0, args_cat).await.expect("call cat");
        assert_eq!(res[0], 0x00, "应返回 ok");
        let count = u32::from_le_bytes(res[1..5].try_into().unwrap());
        assert_eq!(count, 2, "猫应命中 2 条");

        // 精确字节查 "*" -> err(SearchErr.bad_query(...))
        let args_star: Vec<u8> = vec![0x01, 0x00, 0x00, 0x00, b'*', 0x0a];
        let res = client.call(0, args_star).await.expect("call star");
        assert_eq!(res[0], 0x01, "应返回 err");
        assert_eq!(
            u32::from_le_bytes(res[1..5].try_into().unwrap()),
            1,
            "应为分支 1 (bad_query)"
        );
        client.close();
    });
    drop(srv);
    rt.unweave_all();

    // 2. 方向 B：用 x_remote::accept + Session::run 当服务端，验证代理线发出的精确 8 字节参数，
    //    并分别返回 4.1 的三个精确结果字节序列（ok 22 字节、not_ready 9 字节、bad_query 14 字节）
    let (mock_addr, srv_handle) = trt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let iface_s = iface.clone();
        let handle = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let sess = accept(stream, &ServerSecurity::Loopback, &iface_s)
                .await
                .unwrap();
            let _ = sess
                .run(|member, args| async move {
                    assert_eq!(member, 0);
                    // 4.1 精确参数检查
                    let expected_cat = [0x03, 0x00, 0x00, 0x00, 0xe7, 0x8c, 0xab, 0x0a];
                    if args == expected_cat {
                        // 4.1 ok([Hit { title: "a", score: 0.5 }]) 22 字节
                        return Ok(vec![
                            0x00, 0x01, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x01, 0x00,
                            0x00, 0x00, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe0, 0x3f,
                        ]);
                    }
                    let expected_nr = [0x02, 0x00, 0x00, 0x00, b'n', b'r', 0x0a];
                    if args == expected_nr {
                        // 4.1 err(SearchErr.not_ready) 9 字节
                        return Ok(vec![0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
                    }
                    // 4.1 err(SearchErr.bad_query(reason: "x")) 14 字节
                    Ok(vec![
                        0x01, 0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
                        0x00, 0x78,
                    ])
                })
                .await;
        });
        (addr, handle)
    });

    let rt2 = Arc::new(Runtime::new().unwrap());
    let ask_id = rt2.weave(&ask_xs).unwrap();
    let _proxy = rt2
        .connect_remote(ask_id, "search", mock_addr, ClientSecurity::Loopback)
        .unwrap();
    assert_eq!(rt2.state(ask_id), Some(State::Active));
    let ask = Tools::bind(&rt2, ask_id).unwrap();

    assert_eq!(
        unwrap_val(ask.call("find", r#"{"text":"猫"}"#, None).unwrap()),
        json!({"ok": "a\n"})
    );
    assert_eq!(
        unwrap_val(ask.call("find", r#"{"text":"nr"}"#, None).unwrap()),
        json!({"err": "not_ready"})
    );
    assert_eq!(
        unwrap_val(ask.call("find", r#"{"text":"bq"}"#, None).unwrap()),
        json!({"err": {"bad_query": {"reason": "x"}}})
    );
    rt2.unweave_all();
    srv_handle.abort();

    // 3. 覆盖全类型往返：空参数、标量、浮点、Unicode、Bytes、记录、选择、区分类型、List、Map、Option、Result、并集
    let all_pkg = dir.join("all_types");
    fs::create_dir_all(&all_pkg).unwrap();
    fs::write(all_pkg.join("x.pack"), "pack allty @1.0.0\n").unwrap();
    fs::write(
        all_pkg.join("main.x"),
        r#"/// 区分类型。
pub distinct Tag = I64

/// 记录。
pub record Pack {
    /// 整数。
    i: I64
    /// 无符号。
    u: U8
    /// 浮点。
    f: F64
    /// 布尔。
    b: Bool
    /// 字符。
    c: Char
    /// 文字。
    s: String
    /// 字节。
    bs: Bytes
    /// 区分类型。
    tag: Tag
    /// 列表。
    xs: List[I64]
    /// 映射。
    mp: Map[String, I64]
    /// 可选。
    opt: Option[String]
}

/// 选择。
pub choice Kind {
    /// 空。
    zero
    /// 带值。
    one(v: Pack)
}

/// 错误 A。
pub record ErrA {
    /// 码。
    code: I64
}

/// 错误 B。
pub record ErrB {
    /// 文本。
    msg: String
}

/// 全类型接口。
pub interface Echo @1 remote {
    /// 空参数。
    fn empty() -> I64
    /// 往返。
    fn echo(k: Kind) -> Result[Kind, ErrA | ErrB]
}

/// 提供方。
strand Srv @1 {
    /// 提供。
    give e: Echo@1
    weave {
        provide e = self
    }
    fn empty() -> I64 {
        return 777
    }
    fn echo(k: Kind) -> Result[Kind, ErrA | ErrB] {
        return ok(k)
    }
}

/// 消费方。
strand Cli @1 {
    need e: Echo@1
    /// 测试空参数。
    tool test_empty() -> I64 {
        return e.empty()
    }
    /// 测试复合类型往返。
    tool test_echo() -> Bool {
        var m: Map[String, I64] = Map.new()
        m.insert(key: "猫", value: 42)
        const p = Pack {
            i: -123456789,
            u: 250,
            f: -0.25,
            b: true,
            c: '猫',
            s: "你好🌍",
            bs: "abc".bytes(),
            tag: Tag(99),
            xs: [1, 2, 3],
            mp: m,
            opt: some("ok"),
        }
        const res = e.echo(k: Kind.one(v: p)) else {
            return false
        }
        return match res {
            Kind.zero => false
            Kind.one(v) => v.i == -123456789 and v.u == 250 and v.f == -0.25 and v.b and v.c == '猫' and v.s == "你好🌍" and v.xs.len() == 3
        }
    }
}
"#,
    )
    .unwrap();
    let all_out = dir.join("all_out");
    build_x(&all_pkg, &all_out);

    let rt_s = Arc::new(Runtime::new().unwrap());
    let sid = rt_s.weave(&all_out.join("allty.Srv.xs")).unwrap();
    let srv = rt_s
        .export_remote(
            sid,
            "e",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();

    let rt_c = Arc::new(Runtime::new().unwrap());
    let cid = rt_c.weave(&all_out.join("allty.Cli.xs")).unwrap();
    let _p = rt_c
        .connect_remote(cid, "e", srv.addr, ClientSecurity::Loopback)
        .unwrap();
    let cli = Tools::bind(&rt_c, cid).unwrap();
    assert_eq!(
        unwrap_val(cli.call("test_empty", "{}", None).unwrap()),
        json!(777)
    );
    assert_eq!(
        unwrap_val(cli.call("test_echo", "{}", None).unwrap()),
        json!(true)
    );

    rt_c.unweave_all();
    drop(srv);
    rt_s.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- NR3: 非法字节/边界只取消单次调用 + 兼容演进（末尾 Option / 未知分支） ---

#[test]
fn n2_nr3_malformed_wire_and_compat_evolution() {
    let dir = temp_dir("nr3");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack nr3 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 节点（用于测嵌套深度）。
pub record Node {
    /// 子节点。
    child: Option[List[Node]]
}

/// 选项载体。
pub record Item {
    /// 标志。
    flag: Bool
    /// 字符。
    ch: Char
    /// 文字。
    text: String
    /// 映射。
    mp: Map[String, I64]
}

/// 接口。
pub interface Check @1 remote {
    /// 检查复杂记录。
    fn check(it: Item) -> I64
    /// 检查深度。
    fn deep(n: Node) -> I64
}

/// 提供方。
strand Srv @1 {
    /// 提供。
    give c: Check@1
    weave {
        provide c = self
    }
    fn check(it: Item) -> I64 {
        return it.text.len()
    }
    fn deep(n: Node) -> I64 {
        return 1
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&pkg, &out);

    // 提取 Decl
    let xir_dir = dir.join("xir");
    let r = Command::new(bin_path("x"))
        .arg("lower")
        .arg(&pkg)
        .arg("--out")
        .arg(&xir_dir)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let (u, d) = x_xir::check(&fs::read_to_string(xir_dir.join("nr3.Srv.xir")).unwrap());
    assert!(d.is_empty());
    let decl = Decl::of(&u, "nr3.Check").unwrap();
    let iface = Interface::new(decl).unwrap();

    let rt = Arc::new(Runtime::new().unwrap());
    let sid = rt.weave(&out.join("nr3.Srv.xs")).unwrap();
    let srv = rt
        .export_remote(
            sid,
            "c",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();
    let addr = srv.addr;

    // 构造合法 Item: flag=true(1), ch='A'(0x41,0,0,0), text="hi"(2,0,0,0,'h','i'), mp={}(0,0,0,0)
    let valid_item = |flag: u8, ch: u32, text: &[u8], mp: &[u8]| -> Vec<u8> {
        let mut body = Vec::new();
        body.push(flag);
        body.extend(ch.to_le_bytes());
        body.extend((text.len() as u32).to_le_bytes());
        body.extend(text);
        body.extend(mp);
        let mut out = (body.len() as u32).to_le_bytes().to_vec();
        out.extend(body);
        out
    };
    let good_args = valid_item(1, 'A' as u32, b"hi", &0u32.to_le_bytes());

    let trt = rt_tokio();
    trt.block_on(async {
        let client = Client::connect(addr, &ClientSecurity::Loopback, &iface)
            .await
            .unwrap();

        // 1. 截断
        assert!(client.call(0, good_args[..5].to_vec()).await.is_err());
        // 2. 尾随字节
        let mut trailing = good_args.clone();
        trailing.push(0x00);
        assert!(client.call(0, trailing).await.is_err());
        // 3. 错误窗口长度（声明比实际多 10 字节）
        let mut bad_win = good_args.clone();
        bad_win[0..4].copy_from_slice(&((good_args.len() as u32) + 10).to_le_bytes());
        assert!(client.call(0, bad_win).await.is_err());
        // 4. 非法 Bool 标签 2
        assert!(
            client
                .call(0, valid_item(2, 'A' as u32, b"hi", &0u32.to_le_bytes()))
                .await
                .is_err()
        );
        // 5. 非法 Char (0xD800 代理码点)
        assert!(
            client
                .call(0, valid_item(1, 0xD800, b"hi", &0u32.to_le_bytes()))
                .await
                .is_err()
        );
        // 6. 非法 UTF-8
        assert!(
            client
                .call(0, valid_item(1, 'A' as u32, &[0xFF, 0xFE], &0u32.to_le_bytes()))
                .await
                .is_err()
        );
        // 7. Map 重复键 ("a": 1, "a": 2)
        let mut dup_mp = Vec::new();
        dup_mp.extend(2u32.to_le_bytes());
        for v in [1i64, 2i64] {
            dup_mp.extend(1u32.to_le_bytes());
            dup_mp.push(b'a');
            dup_mp.extend(v.to_le_bytes());
        }
        assert!(
            client
                .call(0, valid_item(1, 'A' as u32, b"hi", &dup_mp))
                .await
                .is_err()
        );
        // 8. 超过 100 层嵌套（110 层 Node -> Option -> List -> Node）
        let mut nested = vec![0x01, 0x00, 0x00, 0x00, 0x00]; // Node { child: none }
        for _ in 0..40 {
            // 每层 Node(record) -> Option(some) -> List(1 item) 占 3 层，40*3 = 120 > 100
            let mut inner = vec![0x01]; // Option::some
            inner.extend(1u32.to_le_bytes()); // List len 1
            inner.extend(&nested);
            let mut wrap = (inner.len() as u32).to_le_bytes().to_vec();
            wrap.extend(inner);
            nested = wrap;
        }
        assert!(client.call(1, nested).await.is_err(), "超过 100 层应拒绝");

        // 9. 非法数据只取消本次，下一次合法调用仍成功！
        let ok_res = client
            .call(0, good_args.clone())
            .await
            .expect("非法调用后合法调用应仍成功");
        assert_eq!(ok_res, 2i64.to_le_bytes());

        // 10. 末尾新增 Option 字段：向旧服务端发送带额外尾字段的记录窗口 -> 旧读新自动跳过！
        let mut newer_body = good_args[4..].to_vec();
        newer_body.push(0x01); // 额外 Option[I64] = some(999)
        newer_body.extend(999i64.to_le_bytes());
        let mut newer_args = (newer_body.len() as u32).to_le_bytes().to_vec();
        newer_args.extend(newer_body);
        let ok_res2 = client
            .call(0, newer_args)
            .await
            .expect("旧读新应跳过记录窗口末尾多出的 Option 字段");
        assert_eq!(ok_res2, 2i64.to_le_bytes());

        client.close();
    });

    drop(srv);
    rt.unweave_all();

    // 11. 未知选择分支只影响单次调用，下一次合法调用仍成功
    let acme = workspace_root()
        .join("spec")
        .join("examples")
        .join("acme_search");
    let acme_out = dir.join("acme_out");
    build_x(&acme, &acme_out);
    let ask_xs = acme_out.join("acme_search.Ask.xs");
    let sdecl = Decl::parse(
        &fs::read_to_string(
            workspace_root()
                .join("spec")
                .join("xir-examples")
                .join("search_decl.xir"),
        )
        .unwrap(),
    )
    .unwrap();
    let siface = Interface::new(sdecl).unwrap();
    let (mock_addr, srv_h) = trt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let h = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let sess = accept(stream, &ServerSecurity::Loopback, &siface)
                .await
                .unwrap();
            let _ = sess
                .run(|_, args| async move {
                    if args.starts_with(&[0x03, 0x00, 0x00, 0x00, b'b', b'a', b'd']) {
                        // 返回未知分支 99
                        return Ok(vec![0x01, 99, 0, 0, 0, 0, 0, 0, 0]);
                    }
                    // 返回合法 not_ready
                    Ok(vec![0x01, 0, 0, 0, 0, 0, 0, 0, 0])
                })
                .await;
        });
        (addr, h)
    });
    let rt2 = Arc::new(Runtime::new().unwrap());
    let ask_id = rt2.weave(&ask_xs).unwrap();
    let _p = rt2
        .connect_remote(ask_id, "search", mock_addr, ClientSecurity::Loopback)
        .unwrap();
    let ask = Tools::bind(&rt2, ask_id).unwrap();
    assert!(
        ask.call("find", r#"{"text":"bad"}"#, None).is_err(),
        "未知选择分支应使本次调用失败"
    );
    assert_eq!(
        unwrap_val(ask.call("find", r#"{"text":"ok"}"#, None).unwrap()),
        json!({"err": "not_ready"}),
        "未知选择分支后下一次合法调用应仍成功"
    );
    rt2.unweave_all();
    srv_h.abort();

    let _ = fs::remove_dir_all(&dir);
}

// --- NR4: 指纹与声明双向检查、末尾新增 fn 权限边界、非法帧头断开 ---

#[test]
fn n2_nr4_handshake_checks_and_bad_frames() {
    let base_v1 = Decl::parse(
        r#"xir 0.2
unit "nr4.Svc" library
type "nr4.R" record size 8 align 8 {
    x: "I64" @0
}
iface "nr4.Svc" @1 remote {
    fn f0(r: "nr4.R") -> "I64"
}
"#,
    )
    .unwrap();
    let prov_v1_plus = Decl::parse(
        r#"xir 0.2
unit "nr4.Svc" library
type "nr4.R" record size 8 align 8 {
    x: "I64" @0
}
iface "nr4.Svc" @1 remote {
    fn f0(r: "nr4.R") -> "I64"
    fn f1() -> "I64"
}
"#,
    )
    .unwrap();
    let bad_field = Decl::parse(
        r#"xir 0.2
unit "nr4.Svc" library
type "nr4.R" record size 8 align 8 {
    x: "U64" @0
}
iface "nr4.Svc" @1 remote {
    fn f0(r: "nr4.R") -> "I64"
}
"#,
    )
    .unwrap();
    let bad_ver = Decl::parse(
        r#"xir 0.2
unit "nr4.Svc" library
type "nr4.R" record size 8 align 8 {
    x: "I64" @0
}
iface "nr4.Svc" @2 remote {
    fn f0(r: "nr4.R") -> "I64"
}
"#,
    )
    .unwrap();

    let if_base = Interface::new(base_v1).unwrap();
    let if_prov_plus = Interface::new(prov_v1_plus).unwrap();
    let if_bad_field = Interface::new(bad_field).unwrap();
    let if_bad_ver = Interface::new(bad_ver).unwrap();

    let trt = rt_tokio();
    trt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // 后台持续接受连接并用 if_prov_plus 握手
        let srv_if = if_prov_plus.clone();
        let srv_task = tokio::spawn(async move {
            loop {
                let Ok((s, _)) = listener.accept().await else {
                    break;
                };
                let i = srv_if.clone();
                tokio::spawn(async move {
                    if let Ok(sess) = accept(s, &ServerSecurity::Loopback, &i).await {
                        let _ = sess
                            .run(|member, _args| async move { Ok((member as i64).to_le_bytes().to_vec()) })
                            .await;
                    }
                });
            }
        });

        // 1. 字段不兼容 / 主版本不兼容 -> 握手拒绝
        assert!(
            Client::connect(addr, &ClientSecurity::Loopback, &if_bad_field)
                .await
                .is_err(),
            "嵌套字段类型不同应拒绝握手"
        );
        assert!(
            Client::connect(addr, &ClientSecurity::Loopback, &if_bad_ver)
                .await
                .is_err(),
            "主版本不同应拒绝握手"
        );

        // 2. 服务端末尾多 fn -> 旧客户端可连，可调 member 0，不能调 member 1
        let cli = Client::connect(addr, &ClientSecurity::Loopback, &if_base)
            .await
            .expect("末尾新增 fn 应兼容连接");
        assert_eq!(cli.call(0, vec![]).await.unwrap(), 0i64.to_le_bytes());
        assert!(
            cli.call(1, vec![]).await.is_err(),
            "不得调用握手范围外的成员 1"
        );
        cli.close();

        // 3. 原始 TCP 发送非法帧头 -> 服务端立刻断开
        let mut raw = TcpStream::connect(addr).await.unwrap();
        raw.write_all(b"BAD!\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00")
            .await
            .unwrap();
        let mut buf = [0u8; 64];
        let n = tokio::time::timeout(Duration::from_secs(2), tokio::io::AsyncReadExt::read(&mut raw, &mut buf))
            .await
            .expect("非法帧头应很快断开");
        assert!(n.is_err() || n.unwrap() == 0, "非法帧头后应断开连接");

        srv_task.abort();
    });
}
