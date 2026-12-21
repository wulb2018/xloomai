//! N1 D1, D2 & D4 跨平台测试：std.net 降级、const = fire 降级、网络权限 X0480/X0150 与 listen X0481/X0482 检查。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_n1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn n1_d1_d2_lower_std_net_and_const_fire() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("lower_net");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack net_low @0.1.0\nallow net \"*\"\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net

/// 网络降级测试线。
strand NetLow @1 {
    need http: net.Http@1

    /// 读取并发送请求。
    tool run() -> Result[I64, net.NetErr] uses fire {
        const g = http.get(url: "https://example.com")?
        const p = fire http.send(req: net.Request.post(url: "https://example.com", body: "a", content_type: "text/plain"))?
            compensate none
        return ok(widen(g.status) + widen(p.status))
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    let res = Command::new(&x)
        .args(["lower"])
        .arg(&pkg)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "std.net x lower 失败:\n{}\n{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );

    let xir_path = out_dir.join("net_low.NetLow.xir");
    let chk = Command::new(&x).args(["xir"]).arg(&xir_path).output().unwrap();
    assert_eq!(chk.status.code(), Some(0), "x xir 校验失败:\n{}", String::from_utf8_lossy(&chk.stderr));

    let xir = fs::read_to_string(&xir_path).unwrap();
    assert!(xir.contains("iface \"std.net.Http\" @1"), "应声明 std.net.Http 接口:\n{xir}");
    assert!(xir.contains("need http \"std.net.Http\" @1"), "应声明 need http:\n{xir}");
    assert!(xir.contains("host.call http.get"), "应生成 host.call http.get:\n{xir}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn n1_d4_net_permissions_deps_and_listen_checks() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("d4_perms");

    // 1. 根包缺少 allow net -> X0480；加上 allow net -> 通过；测试文件里的线无需 allow net
    let p1 = dir.join("p1");
    fs::create_dir_all(&p1).unwrap();
    fs::write(p1.join("x.pack"), "pack p1 @0.1.0\n").unwrap();
    fs::write(
        p1.join("main.x"),
        "use std.net\n/// s\nstrand S @1 {\n    need http: net.Http@1\n    weave {\n        log(\"hi\")\n    }\n}\n",
    )
    .unwrap();
    let r_no_allow = Command::new(&x).args(["check"]).arg(&p1).output().unwrap();
    let msg = format!("{}{}", String::from_utf8_lossy(&r_no_allow.stdout), String::from_utf8_lossy(&r_no_allow.stderr));
    assert_ne!(r_no_allow.status.code(), Some(0));
    assert!(msg.contains("X0480"), "根包缺 allow net 应报 X0480:\n{msg}");

    // 改为测试文件里的线，移走 main.x -> 无需 allow net 也通过
    fs::remove_file(p1.join("main.x")).unwrap();
    fs::write(
        p1.join("s_test.x"),
        "use std.net\n/// s\nstrand S @1 {\n    need http: net.Http@1\n    weave {\n        log(\"hi\")\n    }\n}\ntest \"ok\" {\n    expect true\n}\n",
    )
    .unwrap();
    let r_test_ok = Command::new(&x).args(["check"]).arg(&p1).output().unwrap();
    assert_eq!(r_test_ok.status.code(), Some(0), "测试文件里的线不需要 allow net:\n{}", String::from_utf8_lossy(&r_test_ok.stderr));

    // 2. 依赖包需要联网：根包缺 `for dep` 报 X0480；授予 `for dep` 通过；依赖里写 listen 报警告 X0482（退出码 0）；未知 for 报 X0150
    let dep = dir.join("dep_pkg");
    let root = dir.join("root_pkg");
    fs::create_dir_all(&dep).unwrap();
    fs::create_dir_all(&root).unwrap();
    fs::write(dep.join("x.pack"), "pack dep_pkg @0.1.0\nallow net \"api.dep.com\"\nlisten \":9090\" to DepWeb.web\n").unwrap();
    fs::write(
        dep.join("main.x"),
        r#"use std.net
/// 依赖网络线。
strand DepWeb @1 {
    need http: net.Http@1
    /// 入站。
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: req.path())
    }
}
"#,
    )
    .unwrap();
    fs::write(root.join("x.pack"), "pack root_pkg @0.1.0\ndepend dep_pkg @0.1 from path \"../dep_pkg\"\n").unwrap();
    fs::write(root.join("main.x"), "/// 根线。\nstrand Root @1 {\n    weave {\n        log(\"hi\")\n    }\n}\n").unwrap();

    let r_dep_denied = Command::new(&x).args(["check"]).arg(&root).output().unwrap();
    let msg_dep = format!("{}{}", String::from_utf8_lossy(&r_dep_denied.stdout), String::from_utf8_lossy(&r_dep_denied.stderr));
    assert_ne!(r_dep_denied.status.code(), Some(0));
    assert!(msg_dep.contains("X0480"), "依赖未获根包 for 授权应报 X0480:\n{msg_dep}");

    // 根包授予 for dep_pkg -> 通过，且依赖里的 listen 报警告 X0482（退出码 0）
    fs::write(
        root.join("x.pack"),
        "pack root_pkg @0.1.0\ndepend dep_pkg @0.1 from path \"../dep_pkg\"\nallow net \"api.dep.com\" for dep_pkg\n",
    )
    .unwrap();
    let r_dep_ok = Command::new(&x).args(["check"]).arg(&root).output().unwrap();
    let msg_ok = format!("{}{}", String::from_utf8_lossy(&r_dep_ok.stdout), String::from_utf8_lossy(&r_dep_ok.stderr));
    assert_eq!(r_dep_ok.status.code(), Some(0), "根包授予 for dep_pkg 应退出 0:\n{msg_ok}");
    assert!(msg_ok.contains("X0482"), "依赖包写 listen 应报警告 X0482:\n{msg_ok}");

    // for 写不存在的包或根包自己 -> X0150
    fs::write(
        root.join("x.pack"),
        "pack root_pkg @0.1.0\ndepend dep_pkg @0.1 from path \"../dep_pkg\"\nallow net \"api.dep.com\" for dep_pkg\nallow net \"*\" for root_pkg\n",
    )
    .unwrap();
    let r_bad_for = Command::new(&x).args(["check"]).arg(&root).output().unwrap();
    let msg_bf = format!("{}{}", String::from_utf8_lossy(&r_bad_for.stdout), String::from_utf8_lossy(&r_bad_for.stderr));
    assert!(msg_bf.contains("X0150"), "for 写根包自己应报 X0150:\n{msg_bf}");

    // 3. listen 错误检查 X0481（缺线、缺键、非 Handler@1、重复地址）
    let pl = dir.join("p_listen");
    fs::create_dir_all(&pl).unwrap();
    fs::write(
        pl.join("x.pack"),
        "pack p_listen @0.1.0\nlisten \":8080\" to NoStrand.web\nlisten \":8081\" to S.missing\nlisten \":8082\" to S.other\nlisten \":8083\" to S.web\nlisten \":8083\" to S.web\n",
    )
    .unwrap();
    fs::write(
        pl.join("main.x"),
        r#"use std.net
/// 普通接口。
interface Other @1 {
    fn ping() -> I64
}
/// 监听检查线。
strand S @1 {
    /// 入站。
    give web: net.Handler@1
    /// 非 Handler 接口。
    give other: Other@1
    weave {
        provide web = self
        provide other = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: req.path())
    }
    fn ping() -> I64 {
        return 1
    }
}
"#,
    )
    .unwrap();
    let r_l = Command::new(&x).args(["check"]).arg(&pl).output().unwrap();
    let msg_l = format!("{}{}", String::from_utf8_lossy(&r_l.stdout), String::from_utf8_lossy(&r_l.stderr));
    assert_ne!(r_l.status.code(), Some(0));
    assert!(msg_l.matches("X0481").count() >= 4, "应报至少 4 条 X0481:\n{msg_l}");

    let _ = fs::remove_dir_all(&dir);
}
