//! P2 双机验收固定回归测试：断网黑洞、空闲心跳、证书有效期、延迟并发与大结果（PD1–PD7）。
#![cfg(target_arch = "x86_64")]

use serde_json::json;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
    let p = std::env::temp_dir().join(format!("x_tester_a_p2_{tag}_{}", std::process::id()));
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

/// 启动可控回环转发器：支持每方向固定延迟，以及通过 `freeze` 模拟黑洞断网（不关闭 TCP 连接，仅停止搬运字节）。
async fn spawn_relay(
    upstream: SocketAddr,
    delay: Duration,
    freeze: Arc<AtomicBool>,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        while let Ok((cli, _)) = listener.accept().await {
            let up = match TcpStream::connect(upstream).await {
                Ok(s) => s,
                Err(_) => continue,
            };
            let _ = cli.set_nodelay(true);
            let _ = up.set_nodelay(true);
            let (mut cr, mut cw) = cli.into_split();
            let (mut ur, mut uw) = up.into_split();
            let f1 = Arc::clone(&freeze);
            let f2 = Arc::clone(&freeze);

            tokio::spawn(async move {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    while f1.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    let Ok(n) = cr.read(&mut buf).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    while f1.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    if uw.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
            tokio::spawn(async move {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    while f2.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    let Ok(n) = ur.read(&mut buf).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    while f2.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    if cw.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (addr, handle)
}

// --- PD4 & PD7: 证书未生效、已过期、错误原因核对（不退回明文） ---

#[test]
fn p2_pd4_pd7_cert_validity_and_rejection_reasons() {
    let dir = temp_dir("pd4_pd7");
    let newcerts = dir.join("newcerts");
    fs::create_dir_all(&newcerts).unwrap();
    fs::write(dir.join("index.txt"), "").unwrap();
    fs::write(dir.join("serial"), "1000\n").unwrap();

    fs::write(
        dir.join("ca.cnf"),
        "[ca]\ndefault_ca=CA_default\n[CA_default]\ndir=.\ndatabase=index.txt\nunique_subject=no\nnew_certs_dir=newcerts\ncertificate=ca.pem\nserial=serial\nprivate_key=ca.key\ndefault_md=sha256\npolicy=policy_any\nx509_extensions=v3_req\n[policy_any]\ncommonName=supplied\n[req]\ndistinguished_name=dn\nx509_extensions=v3_ca\nprompt=no\n[dn]\nCN=P2TestCA\n[v3_ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n[v3_req]\nsubjectAltName=DNS:localhost\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n",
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
            "-days", "36500", "-config", "ca.cnf",
        ],
    );
    run_openssl(&dir, &["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);

    // 辅助函数：按起止时间签发证书并打包 PKCS#12
    let make_p12 = |tag: &str, start: &str, end: &str| -> Vec<u8> {
        let key = format!("{tag}.key");
        let csr = format!("{tag}.csr");
        let crt = format!("{tag}.crt");
        let p12 = format!("{tag}.p12");
        run_openssl(
            &dir,
            &[
                "req", "-newkey", "rsa:2048", "-nodes", "-keyout", &key, "-out", &csr, "-config",
                "srv.cnf",
            ],
        );
        run_openssl(
            &dir,
            &[
                "ca", "-batch", "-config", "ca.cnf", "-startdate", start, "-enddate", end, "-in",
                &csr, "-out", &crt,
            ],
        );
        run_openssl(
            &dir,
            &[
                "pkcs12", "-export", "-out", &p12, "-inkey", &key, "-in", &crt, "-certfile",
                "ca.pem", "-passout", "pass:p2pass",
            ],
        );
        fs::read(dir.join(&p12)).unwrap()
    };

    let ca_der = fs::read(dir.join("ca.der")).unwrap();
    let expired_p12 = make_p12("exp", "20200101000000Z", "20200102000000Z");
    let future_p12 = make_p12("fut", "20400101000000Z", "20410101000000Z");
    let valid_p12 = make_p12("ok", "20240101000000Z", "20350101000000Z");

    let decl = Decl::parse(
        "xir 0.2\nunit \"p2.S\" library\niface \"p2.S\" @1 remote {\n    fn ping() -> \"I64\"\n}\n",
    )
    .unwrap();
    let iface = Interface::new(decl).unwrap();
    let tok = [0x33u8; 32];
    let bad_tok = [0xCCu8; 32];

    let trt = rt_tokio();
    trt.block_on(async {
        let serve_once = |p12: Vec<u8>, iface: Interface| async move {
            let sec = ServerSecurity::tls(&p12, "p2pass", tok).unwrap();
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = l.local_addr().unwrap();
            let h = tokio::spawn(async move {
                if let Ok((s, _)) = l.accept().await {
                    let _ = accept(s, &sec, &iface).await;
                }
            });
            (addr, h)
        };

        let good_cli = ClientSecurity::tls("localhost".into(), Some(&ca_der), tok).unwrap();

        // PD4: 已过期证书 -> 拒绝且不退回明文
        let (addr_exp, h1) = serve_once(expired_p12, iface.clone()).await;
        let err_exp = Client::connect(addr_exp, &good_cli, &iface)
            .await
            .err()
            .expect("已过期证书必须拒绝");
        assert!(!err_exp.is_empty(), "已过期证书应给出错误原因: {err_exp}");
        h1.abort();

        // PD4: 尚未生效证书 -> 拒绝且不退回明文
        let (addr_fut, h2) = serve_once(future_p12, iface.clone()).await;
        let err_fut = Client::connect(addr_fut, &good_cli, &iface)
            .await
            .err()
            .expect("未生效证书必须拒绝");
        assert!(!err_fut.is_empty(), "未生效证书应给出错误原因: {err_fut}");
        h2.abort();

        // PD7: 有效证书下核对不同拒绝原因（错令牌、错 DNS 名、不受信任 CA）
        let sec_ok = ServerSecurity::tls(&valid_p12, "p2pass", tok).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_ok = l.local_addr().unwrap();
        let iface_s = iface.clone();
        let h_ok = tokio::spawn(async move {
            loop {
                let Ok((s, _)) = l.accept().await else {
                    break;
                };
                let sec = sec_ok.clone();
                let ifc = iface_s.clone();
                tokio::spawn(async move {
                    if let Ok(sess) = accept(s, &sec, &ifc).await {
                        let _ = sess
                            .run(|_, _| async { Ok(1i64.to_le_bytes().to_vec()) })
                            .await;
                    }
                });
            }
        });

        let err_tok = Client::connect(
            addr_ok,
            &ClientSecurity::tls("localhost".into(), Some(&ca_der), bad_tok).unwrap(),
            &iface,
        )
        .await
        .err()
        .expect("错令牌应拒绝");
        let err_dns = Client::connect(
            addr_ok,
            &ClientSecurity::tls("other.example".into(), Some(&ca_der), tok).unwrap(),
            &iface,
        )
        .await
        .err()
        .expect("错 DNS 名应拒绝");
        let err_untrusted = Client::connect(
            addr_ok,
            &ClientSecurity::tls("localhost".into(), None, tok).unwrap(),
            &iface,
        )
        .await
        .err()
        .expect("不受信任 CA 应拒绝");

        assert_ne!(
            err_tok, err_dns,
            "错令牌和错 DNS 名的拒绝原因应可区分: tok={err_tok:?}, dns={err_dns:?}"
        );
        assert!(!err_untrusted.is_empty());

        // 正确凭据可正常连接
        let cli = Client::connect(addr_ok, &good_cli, &iface)
            .await
            .expect("合法证书与令牌应连接成功");
        assert_eq!(cli.call(0, vec![]).await.unwrap(), 1i64.to_le_bytes());
        cli.close();
        h_ok.abort();
    });

    let _ = fs::remove_dir_all(&dir);
}

// --- PD5: 每方向 20ms 延迟，50 个并发调用不串不丢 + 4 MiB 与 15 MiB 大结果逐字节正确 ---

#[test]
fn p2_pd5_latency_concurrency_and_large_payloads() {
    let decl = Decl::parse(
        "xir 0.2\nunit \"p2.Big\" library\niface \"p2.Big\" @1 remote {\n    fn fetch(n: \"I64\") -> \"Bytes\"\n}\n",
    )
    .unwrap();
    let iface = Interface::new(decl).unwrap();

    let trt = rt_tokio();
    trt.block_on(async {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let srv_addr = l.local_addr().unwrap();
        let srv_if = iface.clone();
        let srv_h = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let sess = accept(s, &ServerSecurity::Loopback, &srv_if).await.unwrap();
            let _ = sess
                .run(|_, args| async move {
                    let code = i64::from_le_bytes(args[..8].try_into().unwrap());
                    if code < 0 {
                        // 大结果：-code 字节
                        let size = (-code) as usize;
                        let mut payload = Vec::with_capacity(4 + size);
                        payload.extend((size as u32).to_le_bytes());
                        for i in 0..size {
                            payload.push(((i * 31 + 7) & 0xFF) as u8);
                        }
                        return Ok(payload);
                    }
                    // 普通并发校验：返回 8 字节 (code * 7)
                    let mut out = 8u32.to_le_bytes().to_vec();
                    out.extend((code * 7).to_le_bytes());
                    Ok(out)
                })
                .await;
        });

        let freeze = Arc::new(AtomicBool::new(false));
        let (relay_addr, relay_h) =
            spawn_relay(srv_addr, Duration::from_millis(20), freeze).await;

        let cli = Client::connect(relay_addr, &ClientSecurity::Loopback, &iface)
            .await
            .unwrap();

        // 1. 50 个并发调用不串不丢
        let mut futs = Vec::new();
        for i in 1i64..=50 {
            let c = cli.clone();
            futs.push(tokio::spawn(async move {
                let res = c.call(0, i.to_le_bytes().to_vec()).await.unwrap();
                let got = i64::from_le_bytes(res[4..12].try_into().unwrap());
                assert_eq!(got, i * 7, "并发调用 #{i} 串答");
            }));
        }
        for f in futs {
            f.await.unwrap();
        }

        // 2. 4 MiB 与 15 MiB 大结果逐字节正确
        for size in [4 * 1024 * 1024usize, 15 * 1024 * 1024usize] {
            let res = cli
                .call(0, (-(size as i64)).to_le_bytes().to_vec())
                .await
                .unwrap();
            assert_eq!(res.len(), 4 + size);
            assert_eq!(u32::from_le_bytes(res[0..4].try_into().unwrap()) as usize, size);
            for (idx, &b) in res[4..].iter().enumerate() {
                assert_eq!(
                    b,
                    ((idx * 31 + 7) & 0xFF) as u8,
                    "大小 {size} 在偏移 {idx} 字节不符"
                );
            }
        }

        cli.close();
        relay_h.abort();
        srv_h.abort();
    });
}

// --- PD1 & PD2: 转发黑洞断网 45 秒内发现断线，fire 不自动重放，手动重连恢复 ---

#[test]
fn p2_pd1_pd2_blackhole_disconnect_and_no_fire_replay() {
    let dir = temp_dir("pd1_pd2");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack p2bh @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 远程服务。
pub interface Svc @1 remote {
    /// 读取计数。
    fn count() -> I64
    /// 慢速 fire：加一后等 300ms。
    fn slow_fire() -> I64 uses fire
}

/// 提供方。
strand Prov @1 {
    /// 提供。
    give svc: Svc@1
    var n: I64 = 0
    weave {
        provide svc = self
    }
    fn count() -> I64 {
        return n
    }
    fn slow_fire() -> I64 uses fire {
        set n = n + 1
        wait(300ms)
        return n
    }
}

/// 消费方。
strand Cli @1 {
    need svc: Svc@1
    /// 读计数。
    tool get() -> I64 {
        return svc.count()
    }
    /// 触发 fire。
    tool do_fire() -> I64 uses fire {
        const v = fire svc.slow_fire()
            compensate svc.count()
        return v
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&pkg, &out);

    let rt_s = Arc::new(Runtime::new().unwrap());
    let pid = rt_s.weave(&out.join("p2bh.Prov.xs")).unwrap();
    let srv = rt_s
        .export_remote(
            pid,
            "svc",
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            ServerSecurity::Loopback,
        )
        .unwrap();

    let trt = rt_tokio();
    let freeze = Arc::new(AtomicBool::new(false));
    let (relay_addr, relay_h) =
        trt.block_on(spawn_relay(srv.addr, Duration::ZERO, Arc::clone(&freeze)));

    let rt_c = Arc::new(Runtime::new().unwrap());
    let cid = rt_c.weave(&out.join("p2bh.Cli.xs")).unwrap();
    let proxy1 = rt_c
        .connect_remote(cid, "svc", relay_addr, ClientSecurity::Loopback)
        .unwrap();
    assert_eq!(rt_c.state(cid), Some(State::Active));

    // 启动 slow_fire，50ms 后把转发器冻住（模拟黑洞断网，不关闭连接）
    let rt_call = Arc::clone(&rt_c);
    let call_t = std::thread::spawn(move || {
        Tools::bind(&rt_call, cid)
            .unwrap()
            .call("do_fire", "{}", None)
            .is_ok()
    });
    std::thread::sleep(Duration::from_millis(80));
    let t_freeze = Instant::now();
    freeze.store(true, Ordering::SeqCst);

    // PD1: 45 秒内必须发现断线，在途调用取消，代理和消费方停用
    let ok = call_t.join().unwrap();
    assert!(!ok, "黑洞断网期间在途 fire 调用应取消失败");
    assert!(
        t_freeze.elapsed() < Duration::from_secs(45),
        "黑洞断网应在 45 秒内发现，实际 {:?}",
        t_freeze.elapsed()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while (rt_c.state(proxy1).is_some() || rt_c.state(cid) != Some(State::Inactive))
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(rt_c.state(cid), Some(State::Inactive), "断网后消费方应停用");

    // PD2: 恢复网络后手动重连，提供方计数只加了 1（没有自动重放 fire）
    freeze.store(false, Ordering::SeqCst);
    let _proxy2 = rt_c
        .connect_remote(cid, "svc", relay_addr, ClientSecurity::Loopback)
        .unwrap();
    assert_eq!(rt_c.state(cid), Some(State::Active));
    let got = unwrap_val(
        Tools::bind(&rt_c, cid)
            .unwrap()
            .call("get", "{}", None)
            .unwrap(),
    );
    assert_eq!(got, json!(1), "重连后 fire 计数应只加 1，不得自动重放");

    rt_c.unweave_all();
    relay_h.abort();
    drop(srv);
    rt_s.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- PD3: 空闲超过 30 秒的连接仍能调用（验证 10 秒心跳保活） ---

#[test]
fn p2_pd3_idle_over_30s_heartbeat_keeps_alive() {
    let decl = Decl::parse(
        "xir 0.2\nunit \"p2.Idle\" library\niface \"p2.Idle\" @1 remote {\n    fn ping() -> \"I64\"\n}\n",
    )
    .unwrap();
    let iface = Interface::new(decl).unwrap();

    let trt = rt_tokio();
    trt.block_on(async {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let srv_if = iface.clone();
        let srv_h = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let sess = accept(s, &ServerSecurity::Loopback, &srv_if).await.unwrap();
            let _ = sess
                .run(|_, _| async { Ok(42i64.to_le_bytes().to_vec()) })
                .await;
        });

        let cli = Client::connect(addr, &ClientSecurity::Loopback, &iface)
            .await
            .unwrap();
        assert_eq!(cli.call(0, vec![]).await.unwrap(), 42i64.to_le_bytes());

        // 空闲 33 秒（超过 30 秒断线阈值），靠 10 秒心跳保持连接存活
        tokio::time::sleep(Duration::from_secs(33)).await;
        assert_eq!(
            cli.call(0, vec![]).await.expect("空闲 33 秒后应仍能调用"),
            42i64.to_le_bytes()
        );

        cli.close();
        srv_h.abort();
    });
}
