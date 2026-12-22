//! N1 D3(负例) 与 NP1–NP4 测试：x.pack 网络清单解析、XIR net/listen 校验、v6 镜像信息与 UTF-8 解码示例。

use x_pack::manifest;

// --- D3(负例) & NP1 & NP2: 跨平台 ---

#[test]
fn n1_d3_xir_net_and_listen_errors_and_roundtrip() {
    let valid = r#"xir 0.2
unit "d3.Rt"
iface "std.net.Handler" @1 {
    fn handle(req: "I64") -> "I64"
}
strand "d3.Rt" @1 {
    state size 0 align 1
    give web "std.net.Handler" @1
    weave @d3.Rt.weave frame 4 align 4
    net "*.example.com:8443"
    listen "[::1]:8080" web
}
func @d3.Rt.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;
    let (unit, diags) = x_xir::check(valid);
    assert!(diags.is_empty(), "{diags:?}");
    let printed = x_xir::print(&unit);
    let (_u2, d2) = x_xir::check(&printed);
    assert!(d2.is_empty(), "打印往返失败: {d2:?}");

    // 非法模式全部报 X1011
    for bad_pat in [
        "",
        "http://x.com",
        "x.com/path",
        "a.*.com",
        "x.com:0",
        "x.com:65536",
        "x.com:abc",
        "x..com",
        "[::1",
        "[::1]x",
    ] {
        let s = valid.replace("net \"*.example.com:8443\"", &format!("net \"{bad_pat}\""));
        let (_, ds) = x_xir::check(&s);
        assert!(ds.iter().any(|d| d.code == "X1011"), "非法模式 {bad_pat:?} 应报 X1011: {ds:?}");
    }

    // 非法监听地址与重复监听地址、非 give 键、非 std.net.Handler@1 均报 X1011
    for bad_listen in [
        "listen \"8080\" web",
        "listen \":0\" web",
        "listen \"*:80\" web",
        "listen \":8080\" missing_key",
    ] {
        let s = valid.replace("listen \"[::1]:8080\" web", bad_listen);
        let (_, ds) = x_xir::check(&s);
        assert!(ds.iter().any(|d| d.code == "X1011"), "非法监听 {bad_listen:?} 应报 X1011: {ds:?}");
    }

    // 重复监听同一地址
    let dup = valid.replace(
        "listen \"[::1]:8080\" web",
        "listen \":8080\" web\n    listen \":8080\" web",
    );
    let (_, d_dup) = x_xir::check(&dup);
    assert!(d_dup.iter().any(|d| d.code == "X1011"), "重复监听地址应报 X1011: {d_dup:?}");

    // 非 Handler@1 接口
    let wrong_ver = valid.replace("\"std.net.Handler\" @1", "\"std.net.Handler\" @2");
    let (_, d_ver) = x_xir::check(&wrong_ver);
    assert!(d_ver.iter().any(|d| d.code == "X1011"), "非 @1 Handler 应报 X1011: {d_ver:?}");
}

#[test]
fn n1_np1_np2_manifest_allows_listens_and_x0150_recovery() {
    // NP1: 声明顺序、行号、与 depend 混排、点号两侧空格、通配符/端口/IPv6
    let ok_pack = r#"pack net_app @1.0.0
allow net "*"
depend util @1 from path "../util"
allow net "*.api.example.com:8443" for worker
listen ":8080" to Server . web
allow net "[::1]:9000" for client
listen "[::1]:8443" to Api . h
"#;
    let (pack, diags) = manifest::parse(ok_pack);
    assert!(diags.is_empty(), "合法 x.pack 不应报错: {diags:?}");
    let pack = pack.expect("应解析出 Pack");
    assert_eq!(pack.allows.len(), 3);
    assert_eq!(pack.allows[0].pattern, "*");
    assert_eq!(pack.allows[0].to, None);
    assert_eq!(pack.allows[0].line, 2);
    assert_eq!(pack.allows[1].pattern, "*.api.example.com:8443");
    assert_eq!(pack.allows[1].to.as_deref(), Some("worker"));
    assert_eq!(pack.allows[1].line, 4);
    assert_eq!(pack.allows[2].pattern, "[::1]:9000");
    assert_eq!(pack.allows[2].to.as_deref(), Some("client"));
    assert_eq!(pack.allows[2].line, 6);

    assert_eq!(pack.listens.len(), 2);
    assert_eq!(pack.listens[0].addr, ":8080");
    assert_eq!(pack.listens[0].strand, "Server");
    assert_eq!(pack.listens[0].key, "web");
    assert_eq!(pack.listens[0].line, 5);
    assert_eq!(pack.listens[1].addr, "[::1]:8443");
    assert_eq!(pack.listens[1].strand, "Api");
    assert_eq!(pack.listens[1].key, "h");
    assert_eq!(pack.listens[1].line, 7);

    // NP2: 错误模式/地址/语法报 X0150，且错误行后继续解析
    let bad_pack = r#"allow net "*"
pack net_bad @1.0.0
allow net "http://bad.com"
listen "8080" to S.web
allow net api.com
listen ":8080" to S.web extra
allow net "ok.example.com"
"#;
    let (pack2, diags2) = manifest::parse(bad_pack);
    let x0150_lines: Vec<u32> = diags2.iter().filter(|d| d.code == "X0150").map(|d| d.line).collect();
    assert!(x0150_lines.contains(&1), "pack 前写 allow 应报 X0150: {diags2:?}");
    assert!(x0150_lines.contains(&3), "非法模式应报 X0150: {diags2:?}");
    assert!(x0150_lines.contains(&4), "非法监听地址应报 X0150: {diags2:?}");
    assert!(x0150_lines.contains(&5), "缺引号应报 X0150: {diags2:?}");
    assert!(x0150_lines.contains(&6), "额外字段应报 X0150: {diags2:?}");
    // 错误行后继续解析，第 7 行合法 allow 应被保留
    let p2 = pack2.expect("应继续解析出 Pack");
    assert!(p2.allows.iter().any(|a| a.pattern == "ok.example.com"), "错误行后应继续解析: {p2:?}");
}

// --- D5: 跨平台降级与编译（spec/examples/weather + 依赖包授权传递） ---

#[test]
fn n1_d5_weather_and_dep_lower_build_tools() {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    let mut root_ws = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root_ws.pop();
    root_ws.pop();
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    let x = if let Ok(td) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(td).join("debug").join(exe);
        if p.exists() { p } else { root_ws.join("target").join("debug").join(exe) }
    } else {
        root_ws.join("target").join("debug").join(exe)
    };
    assert!(x.exists(), "请先构建 x: {:?}", x);

    let dir = std::env::temp_dir().join(format!("x_tester_b_n1_d5_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // 1. spec/examples/weather（0.2 有 net/listen，0.1 没有）
    let weather = root_ws.join("spec").join("examples").join("weather");
    if weather.exists() {
        let out02 = dir.join("w02");
        let r02 = Command::new(&x).args(["lower"]).arg(&weather).args(["--out"]).arg(&out02).output().unwrap();
        assert_eq!(r02.status.code(), Some(0), "weather lower 0.2 失败:\n{}", String::from_utf8_lossy(&r02.stderr));
        assert_eq!(Command::new(&x).args(["xir"]).arg(&out02).output().unwrap().status.code(), Some(0));

        let out01 = dir.join("w01");
        let r01 = Command::new(&x).args(["lower", "--xir", "0.1"]).arg(&weather).args(["--out"]).arg(&out01).output().unwrap();
        assert_eq!(r01.status.code(), Some(0));
        for entry in fs::read_dir(&out01).unwrap().flatten() {
            let txt = fs::read_to_string(entry.path()).unwrap();
            assert!(!txt.contains("\n    net ") && !txt.contains("\n    listen "), "0.1 不应含 net/listen:\n{txt}");
        }
    }

    // 2. 根包 + 依赖包：x lower / x build 根包产出依赖包线且用根包 for 授权、去掉依赖 listen；x tools 只列根包线
    let dep = dir.join("dep");
    let app = dir.join("app");
    fs::create_dir_all(&dep).unwrap();
    fs::create_dir_all(&app).unwrap();
    fs::write(dep.join("x.pack"), "pack dep @0.1.0\nallow net \"self.only.com\"\nlisten \":9999\" to DepS.web\n").unwrap();
    fs::write(
        dep.join("main.x"),
        r#"use std.net
/// 依赖线。
strand DepS @1 {
    need http: net.Http@1
    /// 入站。
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: "dep")
    }
    /// 依赖工具。
    tool dep_tool() -> I64 {
        return 1
    }
}
"#,
    )
    .unwrap();
    fs::write(
        app.join("x.pack"),
        "pack app @0.1.0\ndepend dep @0.1 from path \"../dep\"\nallow net \"root.api.com\"\nallow net \"root.api.com\"\nallow net \"granted.dep.com\" for dep\nlisten \":8080\" to AppS.web\n",
    )
    .unwrap();
    fs::write(
        app.join("main.x"),
        r#"use std.net
/// 根网络线。
strand AppS @1 {
    need http: net.Http@1
    /// 入站。
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: "app")
    }
    /// 根工具。
    tool app_tool() -> I64 {
        return 2
    }
}
/// 不联网线。
strand LocalOnly @1 {
    weave {
        log("local")
    }
}
"#,
    )
    .unwrap();

    let out_app = dir.join("out_app");
    let r_low = Command::new(&x).args(["lower"]).arg(&app).args(["--out"]).arg(&out_app).output().unwrap();
    assert_eq!(r_low.status.code(), Some(0), "app lower 失败:\n{}", String::from_utf8_lossy(&r_low.stderr));
    assert_eq!(Command::new(&x).args(["xir"]).arg(&out_app).output().unwrap().status.code(), Some(0));

    let app_xir = fs::read_to_string(out_app.join("app.AppS.xir")).unwrap();
    assert_eq!(app_xir.matches("net \"root.api.com\"").count(), 1, "重复 allow net 应去重:\n{app_xir}");
    assert!(!app_xir.contains("granted.dep.com"), "for dep 不应出现在根线:\n{app_xir}");
    assert!(app_xir.contains("listen \":8080\" web"), "根线应有 listen:\n{app_xir}");

    let local_xir = fs::read_to_string(out_app.join("app.LocalOnly.xir")).unwrap();
    assert!(!local_xir.contains("net \"") && !local_xir.contains("listen \""), "不联网线不应有 net/listen:\n{local_xir}");

    let dep_xir = fs::read_to_string(out_app.join("dep.DepS.xir")).unwrap();
    assert!(dep_xir.contains("net \"granted.dep.com\""), "依赖线应使用根包 for 授权:\n{dep_xir}");
    assert!(!dep_xir.contains("self.only.com"), "依赖自己的 allow net 不应生效:\n{dep_xir}");
    assert!(!dep_xir.contains("listen \""), "依赖的 listen 不应出现:\n{dep_xir}");

    // x tools 根包只列根包自己的线
    let r_tools = Command::new(&x).args(["tools"]).arg(&app).output().unwrap();
    let tools_out = String::from_utf8_lossy(&r_tools.stdout);
    assert_eq!(r_tools.status.code(), Some(0));
    assert!(tools_out.contains("app.AppS") && !tools_out.contains("dep.DepS"), "x tools 应只列根包线:\n{tools_out}");

    let _ = fs::remove_dir_all(&dir);
}

// --- NP3 & NP4: Windows x64 MSVC 镜像网络声明校验与 utf8.x 端到端 ---

#[cfg(target_arch = "x86_64")]
mod win_n1 {
    use serde_json::{Value, json};
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use x_agent::{Response, Tools};
    use x_runtime::{Runtime, State};

    fn workspace_root() -> PathBuf {
        let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        dir.pop();
        dir.pop();
        dir
    }

    fn x_bin() -> PathBuf {
        if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
            let p = PathBuf::from(target_dir).join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX));
            if p.exists() {
                return p;
            }
        }
        workspace_root().join("target").join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX))
    }

    fn temp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("x_tester_b_n1_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("create temp dir");
        p
    }

    #[test]
    fn n1_np3_v6_image_nets_and_listens_metadata() {
        let dir = temp_dir("np3");
        // 用 x lower 生成含真实 std.net.Handler@1 布局的 XIR，再注入 net / listen 声明
        let src = dir.join("web.x");
        fs::write(
            &src,
            r#"use std.net
/// Web 处理线。
strand Web @1 {
    /// 入站处理。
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
        let xir_dir = dir.join("xir");
        let lr = Command::new(x_bin())
            .args(["lower"])
            .arg(&src)
            .args(["--out"])
            .arg(&xir_dir)
            .output()
            .unwrap();
        assert_eq!(lr.status.code(), Some(0), "lower 失败: {}", String::from_utf8_lossy(&lr.stderr));
        let base_xir = fs::read_to_string(xir_dir.join("web.Web.xir")).unwrap();
        let xir_v1 = base_xir.replace(
            "    give web \"std.net.Handler\" @1\n",
            "    give web \"std.net.Handler\" @1\n    net \"api.example.com:443\"\n    net \"[::1]:8080\"\n    listen \"127.0.0.1:18080\" web\n",
        );
        let xir_v2 = base_xir.replace(
            "    give web \"std.net.Handler\" @1\n",
            "    give web \"std.net.Handler\" @1\n    net \"*.new.com\"\n    net \"[::1]:8080\"\n    listen \"127.0.0.1:19090\" web\n",
        );

        let xs1 = dir.join("web_v1.xs");
        let xs2 = dir.join("web_v2.xs");
        let u1 = x_codegen::read_unit(&xir_v1).unwrap();
        let u2 = x_codegen::read_unit(&xir_v2).unwrap();
        x_codegen::build(&u1, &xs1).unwrap();
        x_codegen::build(&u2, &xs2).unwrap();

        let rt = Runtime::new().unwrap();
        let id1 = rt.weave(&xs1).unwrap();
        let info1 = rt.image_info(id1).unwrap();
        assert_eq!(info1.nets, vec!["api.example.com:443", "[::1]:8080"]);
        assert_eq!(
            info1.listens,
            std::collections::BTreeMap::from([("127.0.0.1:18080".to_owned(), "web".to_owned())])
        );

        let id2 = rt.reweave(id1, &xs2).unwrap();
        let info2 = rt.image_info(id2).unwrap();
        assert_eq!(info2.nets, vec!["*.new.com", "[::1]:8080"]);
        assert_eq!(
            info2.listens,
            std::collections::BTreeMap::from([("127.0.0.1:19090".to_owned(), "web".to_owned())])
        );

        rt.unweave_all();
    }

    #[test]
    fn n1_np4_utf8_demo_strict_and_lossy_decode() {
        let dir = temp_dir("np4_utf8");
        let utf8_src = workspace_root().join("runtime").join("host").join("demo").join("utf8.x");
        let out = dir.join("out");
        let res = Command::new(x_bin())
            .args(["build"])
            .arg(&utf8_src)
            .args(["--out"])
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(res.status.code(), Some(0), "utf8.x build 失败:\n{}", String::from_utf8_lossy(&res.stderr));

        let xs = out.join("utf8.Reader.xs");
        let rt = Runtime::new().unwrap();
        let id = rt.weave(&xs).unwrap();
        assert_eq!(rt.state(id), Some(State::Active));
        let tools = Tools::bind(&rt, id).unwrap();

        let call = |name: &str, b64: &str| -> Value {
            let arg = serde_json::to_string(&json!({"body": b64})).unwrap();
            match tools.call(name, &arg, None).unwrap() {
                Response::Value(v) => v,
                Response::Draft(_) => panic!("expected Value"),
            }
        };

        // 1. 空字节 ""
        assert_eq!(call("decode", ""), json!(""));
        assert_eq!(call("preview_text", ""), json!(""));

        // 2. 中文 "你好" = E4 BD A0 E5 A5 BD -> base64 "5L2g5aW9"
        assert_eq!(call("decode", "5L2g5aW9"), json!("你好"));
        assert_eq!(call("preview_text", "5L2g5aW9"), json!("你好"));

        // 3. 嵌入 NUL: "a\0b" = 61 00 62 -> base64 "YQBi"
        assert_eq!(call("decode", "YQBi"), json!("a\u{0000}b"));
        assert_eq!(call("preview_text", "YQBi"), json!("a\u{0000}b"));

        // 4. 无效首字节: [0x61, 0xFF, 0x62] -> base64 "Yf9i"
        assert_eq!(call("decode", "Yf9i"), json!(null));
        assert_eq!(call("preview_text", "Yf9i"), json!("a\u{FFFD}b"));

        // 5. 截断多字节: [0xE4, 0xB8] -> base64 "5Lg="
        assert_eq!(call("decode", "5Lg="), json!(null));
        assert_eq!(call("preview_text", "5Lg="), json!("\u{FFFD}"));

        // 反复调用后拆出，内存归零
        for _ in 0..20 {
            let _ = call("preview_text", "Yf9i");
            let _ = call("decode", "5L2g5aW9");
        }
        drop(tools);
        rt.unweave_all();
        assert_eq!(rt.live_region_bytes(), 0);
    }
}
