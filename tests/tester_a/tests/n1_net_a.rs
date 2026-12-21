//! N1 D1 & D2 跨平台降级测试：std.net 降级与 const = fire 降级后通过 x xir 校验。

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
    let src = dir.join("net_low.x");
    fs::write(
        &src,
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
        .arg(&src)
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
