//! N2 传输、代理与编解码测试：NR5–NR8（并发/取消、断线/重连/拆出、跨 Replace、TLS 与 Loopback）。
#![cfg(target_arch = "x86_64")]

use serde_json::json;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Notify;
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
    let p = std::env::temp_dir().join(format!("x_tester_a_nrl_{tag}_{}", std::process::id()));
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

// --- NR5: 乱序并发、64 在途上限、取消单个等待 ---

#[test]
fn n2_nr5_concurrency_out_of_order_limit_and_cancel() {
    let decl = Decl::parse(
        r#"xir 0.2
unit "nr5.Svc" library
iface "nr5.Svc" @1 remote {
    fn work(id: "I64") -> "I64"
}
"#,
    )
    .unwrap();
    let iface = Interface::new(decl).unwrap();

    let trt = rt_tokio();
    trt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let gate = Arc::new(Notify::new());
        let in_flight = Arc::new(AtomicUsize::new(0));
        let cancel_observed = Arc::new(AtomicBool::new(false));

        let srv_if = iface.clone();
        let gate_s = Arc::clone(&gate);
        let in_flight_s = Arc::clone(&in_flight);
        let cancel_s = Arc::clone(&cancel_observed);

        let srv_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let sess = accept(stream, &ServerSecurity::Loopback, &srv_if)
                .await
                .unwrap();
            let _ = sess
                .run(move |_member, args| {
                    let g = Arc::clone(&gate_s);
                    let inf = Arc::clone(&in_flight_s);
                    let co = Arc::clone(&cancel_s);
                    async move {
                        let code = i64::from_le_bytes(args[..8].try_into().unwrap());
                        if code == 1 {
                            // 慢调用：120ms 后返回 101
                            tokio::time::sleep(Duration::from_millis(120)).await;
                            return Ok(101i64.to_le_bytes().to_vec());
                        }
                        if code == 2 {
                            // 快调用：立刻返回 202
                            return Ok(202i64.to_le_bytes().to_vec());
                        }
                        if code == 999 {
                            // 等待取消的调用：用 Drop guard 检测服务端任务是否被取消
                            struct DropFlag(Arc<AtomicBool>);
                            impl Drop for DropFlag {
                                fn drop(&mut self) {
                                    self.0.store(true, Ordering::SeqCst);
                                }
                            }
                            let _guard = DropFlag(co);
                            tokio::time::sleep(Duration::from_secs(30)).await;
                            return Ok(999i64.to_le_bytes().to_vec());
                        }
                        // 限流测试调用：卡在 gate 上直到放行
                        inf.fetch_add(1, Ordering::SeqCst);
                        g.notified().await;
                        Ok((code + 1000).to_le_bytes().to_vec())
                    }
                })
                .await;
        });

        let client = Client::connect(addr, &ClientSecurity::Loopback, &iface)
            .await
            .unwrap();

        // 1. 乱序完成不串回答
        let c1 = client.clone();
        let c2 = client.clone();
        let f1 = tokio::spawn(async move { c1.call(0, 1i64.to_le_bytes().to_vec()).await });
        tokio::time::sleep(Duration::from_millis(15)).await;
        let f2 = tokio::spawn(async move { c2.call(0, 2i64.to_le_bytes().to_vec()).await });
        let r2 = f2.await.unwrap().unwrap();
        assert_eq!(r2, 202i64.to_le_bytes());
        let r1 = f1.await.unwrap().unwrap();
        assert_eq!(r1, 101i64.to_le_bytes());

        // 2. 取消单个等待：服务端任务被停止，且其他调用和后续请求不受影响
        let c_cancel = client.clone();
        let cancel_fut = c_cancel.call(0, 999i64.to_le_bytes().to_vec());
        let timed = tokio::time::timeout(Duration::from_millis(80), cancel_fut).await;
        assert!(timed.is_err(), "长调用应被客户端超时放弃（取消）");
        // 等服务端收到 CANCEL 并停止任务
        let mut stopped = false;
        for _ in 0..40 {
            if cancel_observed.load(Ordering::SeqCst) {
                stopped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(stopped, "客户端取消后服务端任务应停止");
        assert_eq!(
            client.call(0, 2i64.to_le_bytes().to_vec()).await.unwrap(),
            202i64.to_le_bytes(),
            "取消后后续请求应仍正常"
        );

        // 3. 超过 64 个在途：第 65 个被拒绝，前 64 个正常完成
        let mut handles = Vec::new();
        for i in 10i64..74 {
            let c = client.clone();
            handles.push(tokio::spawn(async move {
                (i, c.call(0, i.to_le_bytes().to_vec()).await)
            }));
        }
        for _ in 0..80 {
            if in_flight.load(Ordering::SeqCst) == 64 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert_eq!(in_flight.load(Ordering::SeqCst), 64);

        // 第 65 个调用应立即失败（只拒绝超额调用）
        assert!(
            client.call(0, 888i64.to_le_bytes().to_vec()).await.is_err(),
            "超过 64 个在途应拒绝第 65 个调用"
        );

        // 放行全部 64 个，核对全部成功且无串答
        gate.notify_waiters();
        for h in handles {
            let (i, res) = h.await.unwrap();
            assert_eq!(res.unwrap(), (i + 1000).to_le_bytes());
        }

        client.close();
        srv_task.abort();
    });
}

// --- NR6: 断线撤走代理、during 退出、不自动重放 fire、显式重连、三种拆出顺序 ---

#[test]
fn n2_nr6_disconnect_during_reconnect_and_teardown_orders() {
    let dir = temp_dir("nr6");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack nr6 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 远程服务。
pub interface Svc @1 remote {
    /// 获取计数。
    fn ping() -> I64
    /// 副作用操作。
    fn bump() -> I64 uses fire
}

/// 提供方。
strand Prov @1 {
    /// 提供。
    give svc: Svc@1
    var n: I64 = 0
    weave {
        provide svc = self
    }
    fn ping() -> I64 {
        return n
    }
    fn bump() -> I64 uses fire {
        set n = n + 1
        return n
    }
}

/// 必需依赖消费方。
strand ReqCli @1 {
    need svc: Svc@1
    /// 调 ping。
    tool get() -> I64 {
        return svc.ping()
    }
    /// 调 fire。
    tool inc() -> I64 uses fire {
        const v = fire svc.bump()
            compensate svc.ping()
        return v
    }
}

/// 可选依赖 + during 消费方。
strand OptCli @1 {
    need svc: Svc@1 optional
    var active: Bool = false

    weave {
        during svc {
            do enter() undo leave()
        }
    }

    fn enter() -> Unit {
        set active = true
    }

    fn leave() -> Unit {
        set active = false
    }

    /// 是否在 during 中。
    tool is_in_during() -> Bool {
        return active
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&pkg, &out);
    let prov_xs = out.join("nr6.Prov.xs");
    let req_xs = out.join("nr6.ReqCli.xs");
    let opt_xs = out.join("nr6.OptCli.xs");

    let rt_s = Arc::new(Runtime::new().unwrap());
    let pid = rt_s.weave(&prov_xs).unwrap();
    let srv = rt_s
        .export_remote(
            pid,
            "svc",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();

    let rt_c = Arc::new(Runtime::new().unwrap());
    let req_id = rt_c.weave(&req_xs).unwrap();
    let opt_id = rt_c.weave(&opt_xs).unwrap();
    assert_eq!(rt_c.state(req_id), Some(State::Inactive));
    assert_eq!(rt_c.state(opt_id), Some(State::Active));

    let proxy1 = rt_c
        .connect_remote(req_id, "svc", srv.addr, ClientSecurity::Loopback)
        .unwrap();
    assert_eq!(rt_c.state(req_id), Some(State::Active));
    let opt_tools = Tools::bind(&rt_c, opt_id).unwrap();
    assert_eq!(
        unwrap_val(opt_tools.call("is_in_during", "{}", None).unwrap()),
        json!(true)
    );
    let req_tools = Tools::bind(&rt_c, req_id).unwrap();
    assert_eq!(
        unwrap_val(req_tools.call("inc", "{}", None).unwrap()),
        json!(1)
    );

    // 强制断开连接：丢弃 RemoteServer 并拆出提供方 -> 代理自动撤走，ReqCli 停用，OptCli 退出 during
    drop(srv);
    rt_s.unweave(pid);
    let mut disconnected = false;
    for _ in 0..60 {
        if rt_c.state(proxy1).is_none() && rt_c.state(req_id) == Some(State::Inactive) {
            disconnected = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(disconnected, "断线后代理应撤走且必需依赖应停用");
    assert_eq!(
        unwrap_val(opt_tools.call("is_in_during", "{}", None).unwrap()),
        json!(false),
        "断线后可选 during 应退出"
    );

    // 重新启动提供方并显式重连 -> 再次激活，fire 不会被自动重放（计数仍从 0 起）
    let pid2 = rt_s.weave(&prov_xs).unwrap();
    let srv2 = rt_s
        .export_remote(
            pid2,
            "svc",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();
    let proxy2 = rt_c
        .connect_remote(req_id, "svc", srv2.addr, ClientSecurity::Loopback)
        .unwrap();
    assert_eq!(rt_c.state(req_id), Some(State::Active));
    assert_eq!(
        unwrap_val(req_tools.call("get", "{}", None).unwrap()),
        json!(0),
        "重连后不应自动重放上次 fire"
    );
    assert_eq!(
        unwrap_val(opt_tools.call("is_in_during", "{}", None).unwrap()),
        json!(true)
    );

    // 三种拆出顺序都能干净收尾：
    // 顺序 1: 代理先拆
    rt_c.unweave(proxy2);
    assert_eq!(rt_c.state(req_id), Some(State::Inactive));
    // 顺序 2: 消费者先拆
    let proxy3 = rt_c
        .connect_remote(req_id, "svc", srv2.addr, ClientSecurity::Loopback)
        .unwrap();
    rt_c.unweave(req_id);
    rt_c.unweave(opt_id);
    rt_c.unweave(proxy3);
    // 顺序 3: 提供方先拆
    let req_id2 = rt_c.weave(&req_xs).unwrap();
    let _proxy4 = rt_c
        .connect_remote(req_id2, "svc", srv2.addr, ClientSecurity::Loopback)
        .unwrap();
    rt_s.unweave(pid2);
    drop(srv2);
    rt_c.unweave_all();
    rt_s.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}

// --- NR7: 同连接跨 Replace（兼容切换、不兼容断开）、拆出后端口关闭、新线不继承端口 ---

#[test]
fn n2_nr7_replace_across_connection_and_port_lifecycle() {
    let dir = temp_dir("nr7");

    let build_ver = |tag: &str, code: &str| -> PathBuf {
        let p = dir.join(tag);
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("x.pack"), "pack nr7 @1.0.0\n").unwrap();
        fs::write(p.join("main.x"), code).unwrap();
        let o = dir.join(format!("out_{tag}"));
        build_x(&p, &o);
        o
    };

    let out_v1 = build_ver(
        "v1",
        r#"/// 响应记录。
pub record Ans {
    /// 值。
    v: I64
}
/// 接口。
pub interface Svc @1 remote {
    /// 读取版本值。
    fn val() -> Ans
}
/// 提供方 v1。
strand Prov @1 {
    /// 提供。
    give svc: Svc@1
    weave {
        provide svc = self
    }
    fn val() -> Ans {
        return Ans { v: 1 }
    }
}
/// 消费方。
strand Cli @1 {
    need svc: Svc@1
    /// 读取。
    tool get() -> I64 {
        return svc.val().v
    }
}
"#,
    );

    // 兼容 v2：记录末尾加 Option 字段，返回 v=2
    let out_v2 = build_ver(
        "v2",
        r#"/// 响应记录（末尾增 Option）。
pub record Ans {
    /// 值。
    v: I64
    /// 附加说明。
    note: Option[String]
}
/// 接口。
pub interface Svc @1 remote {
    /// 读取版本值。
    fn val() -> Ans
}
/// 提供方 v2。
strand Prov @1 {
    /// 提供。
    give svc: Svc@1
    weave {
        provide svc = self
    }
    fn val() -> Ans {
        return Ans { v: 2, note: some("v2") }
    }
}
"#,
    );

    // 不兼容 v3：字段 v 类型从 I64 改为 U64
    let out_v3 = build_ver(
        "v3",
        r#"/// 不兼容记录。
pub record Ans {
    /// 值。
    v: U64
}
/// 接口。
pub interface Svc @1 remote {
    /// 读取版本值。
    fn val() -> Ans
}
/// 提供方 v3。
strand Prov @1 {
    /// 提供。
    give svc: Svc@1
    weave {
        provide svc = self
    }
    fn val() -> Ans {
        return Ans { v: 3 }
    }
}
"#,
    );

    let rt_s = Arc::new(Runtime::new().unwrap());
    let pid1 = rt_s.weave(&out_v1.join("nr7.Prov.xs")).unwrap();
    let srv = rt_s
        .export_remote(
            pid1,
            "svc",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();
    let addr = srv.addr;

    let rt_c = Arc::new(Runtime::new().unwrap());
    let cid = rt_c.weave(&out_v1.join("nr7.Cli.xs")).unwrap();
    let proxy = rt_c
        .connect_remote(cid, "svc", addr, ClientSecurity::Loopback)
        .unwrap();
    let cli = Tools::bind(&rt_c, cid).unwrap();
    assert_eq!(unwrap_val(cli.call("get", "{}", None).unwrap()), json!(1));

    // 1. 失败的 reweave（回滚）保留服务
    assert!(rt_s.reweave(pid1, &dir.join("missing.xs")).is_err());
    assert_eq!(
        unwrap_val(cli.call("get", "{}", None).unwrap()),
        json!(1),
        "回滚后原连接应继续工作"
    );

    // 2. 兼容 reweave 到 v2：同一条连接直接路由到新实例
    let pid2 = rt_s.reweave(pid1, &out_v2.join("nr7.Prov.xs")).unwrap();
    assert_eq!(
        unwrap_val(cli.call("get", "{}", None).unwrap()),
        json!(2),
        "兼容 Replace 后同一条连接应返回新实例的值 2"
    );

    // 3. 不兼容 reweave 到 v3：断开现有连接
    let pid3 = rt_s.reweave(pid2, &out_v3.join("nr7.Prov.xs")).unwrap();
    let mut dropped = false;
    for _ in 0..60 {
        if rt_c.state(proxy).is_none() {
            dropped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(dropped, "不兼容 Replace 后旧连接应被断开");

    // 4. 拆出提供方后端口关闭，单纯插入相同键的新线不能继承端口
    rt_s.unweave(pid3);
    std::thread::sleep(Duration::from_millis(100));
    let _pid_new = rt_s.weave(&out_v1.join("nr7.Prov.xs")).unwrap();
    assert!(
        rt_c.connect_remote(cid, "svc", addr, ClientSecurity::Loopback)
            .is_err(),
        "拆出后端口应关闭，新插入的同名键线不得继承端口"
    );

    drop(srv);
    rt_c.unweave_all();
    rt_s.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- NR8: TLS（临时证书、CA、DNS 名、令牌、不降级）与 Loopback 非回环拒绝 ---

fn run_openssl(dir: &Path, args: &[&str]) {
    let out = Command::new("openssl")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run openssl");
    assert!(
        out.status.success(),
        "openssl {:?} 失败:\nstdout={}\nstderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn n2_nr8_tls_auth_no_downgrade_and_loopback_enforcement() {
    let dir = temp_dir("nr8");
    let acme = workspace_root()
        .join("spec")
        .join("examples")
        .join("acme_search");
    let out = dir.join("acme_out");
    build_x(&acme, &out);
    let index_xs = out.join("acme_search.Index.xs");
    let ask_xs = out.join("acme_search.Ask.xs");

    // 1. 生成临时 CA 与带 DNS:localhost SAN 的服务端证书及 PKCS#12（不修改系统信任库）
    fs::write(
        dir.join("ca.cnf"),
        "[req]\ndistinguished_name=dn\nx509_extensions=v3_ca\nprompt=no\n[dn]\nCN=XTestCA\n[v3_ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n",
    )
    .unwrap();
    fs::write(
        dir.join("srv.cnf"),
        "[req]\ndistinguished_name=dn\nreq_extensions=v3_req\nprompt=no\n[dn]\nCN=localhost\n[v3_req]\nsubjectAltName=DNS:localhost\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();

    run_openssl(
        &dir,
        &[
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem",
            "-days", "1", "-config", "ca.cnf",
        ],
    );
    run_openssl(&dir, &["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);
    run_openssl(
        &dir,
        &[
            "req", "-newkey", "rsa:2048", "-nodes", "-keyout", "srv.key", "-out", "srv.csr",
            "-config", "srv.cnf",
        ],
    );
    run_openssl(
        &dir,
        &[
            "x509", "-req", "-in", "srv.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-out", "srv.crt", "-days", "1", "-extfile", "srv.cnf",
            "-extensions", "v3_req",
        ],
    );
    run_openssl(
        &dir,
        &[
            "pkcs12", "-export", "-out", "srv.p12", "-inkey", "srv.key", "-in", "srv.crt",
            "-certfile", "ca.pem", "-passout", "pass:testpass",
        ],
    );

    let p12 = fs::read(dir.join("srv.p12")).unwrap();
    let ca_der = fs::read(dir.join("ca.der")).unwrap();
    let token: [u8; 32] = [0x5A; 32];
    let bad_token: [u8; 32] = [0xA5; 32];

    let rt_s = Arc::new(Runtime::new().unwrap());
    let idx_id = rt_s.weave(&index_xs).unwrap();

    // Loopback 拒绝非回环监听地址
    assert!(
        rt_s.export_remote(
            idx_id,
            "search",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
            ServerSecurity::Loopback,
        )
        .is_err(),
        "Loopback 应拒绝 0.0.0.0"
    );

    let srv_sec = ServerSecurity::tls(&p12, "testpass", token).expect("ServerSecurity::tls");
    let srv = rt_s
        .export_remote(
            idx_id,
            "search",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            srv_sec,
        )
        .unwrap();
    let addr = srv.addr;

    let rt_c = Arc::new(Runtime::new().unwrap());
    let ask_id = rt_c.weave(&ask_xs).unwrap();

    // Loopback 拒绝非回环目标地址
    assert!(
        rt_c.connect_remote(
            ask_id,
            "search",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 12345),
            ClientSecurity::Loopback,
        )
        .is_err(),
        "ClientSecurity::Loopback 应拒绝非回环地址"
    );

    // 2. 证书不受信（未提供私有 CA）-> 拒绝
    let no_ca = ClientSecurity::tls("localhost".into(), None, token).unwrap();
    assert!(
        rt_c.connect_remote(ask_id, "search", addr, no_ca).is_err(),
        "未信任私有 CA 应拒绝"
    );

    // 3. DNS 名称不符 -> 拒绝
    let bad_name = ClientSecurity::tls("wrong.local".into(), Some(&ca_der), token).unwrap();
    assert!(
        rt_c.connect_remote(ask_id, "search", addr, bad_name)
            .is_err(),
        "DNS 名称不符应拒绝"
    );

    // 4. 令牌错误 -> 拒绝
    let wrong_tok = ClientSecurity::tls("localhost".into(), Some(&ca_der), bad_token).unwrap();
    assert!(
        rt_c.connect_remote(ask_id, "search", addr, wrong_tok)
            .is_err(),
        "令牌错误应拒绝"
    );

    // 5. 明文客户端连 TLS 服务端（不得自动降级）-> 拒绝
    assert!(
        rt_c.connect_remote(ask_id, "search", addr, ClientSecurity::Loopback)
            .is_err(),
        "不得自动降级为明文"
    );
    assert_eq!(rt_c.state(ask_id), Some(State::Inactive));

    // 6. 正确证书、DNS 名、令牌 -> 成功激活并调用
    let good_cli = ClientSecurity::tls("localhost".into(), Some(&ca_der), token).unwrap();
    let _proxy = rt_c
        .connect_remote(ask_id, "search", addr, good_cli)
        .expect("正确 TLS 凭据应连接成功");
    assert_eq!(rt_c.state(ask_id), Some(State::Active));

    let ask = Tools::bind(&rt_c, ask_id).unwrap();
    let res = unwrap_val(ask.call("find", r#"{"text":"猫"}"#, None).unwrap());
    assert_eq!(res, json!({"ok": "猫的习性\n怎样养猫\n"}));

    rt_c.unweave_all();
    drop(srv);
    rt_s.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}
