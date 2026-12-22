//! I2 测试：宿主保管的 key 语言侧（KY1–KY5）及包清单 P8。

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
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_ky_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- KY1 & P8: x.pack allow key 名字边界与非法写法 ---

#[test]
fn i2_ky1_p8_manifest_allow_key_validation() {
    let dir = temp_dir("ky1");
    let x = x_bin();

    // 合法边界：1 字符、64 字符
    let len64 = "a".repeat(64);
    let ok_pkg = dir.join("ok_pkg");
    fs::create_dir_all(&ok_pkg).unwrap();
    fs::write(
        ok_pkg.join("x.pack"),
        format!(
            "pack okpkg @1.0.0\nallow key \"a\"\nallow key \"{len64}\"\nallow net \"api.example.com\"\n"
        ),
    )
    .unwrap();
    fs::write(ok_pkg.join("main.x"), "fn hi() -> I64 {\n    return 1\n}\n").unwrap();
    let r = Command::new(&x).arg("check").arg(&ok_pkg).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "1 字符与 64 字符 key 名应通过:\n{}",
        String::from_utf8_lossy(&r.stdout)
    );

    // 非法写法全部报 X0150
    let len65 = "a".repeat(65);
    let bad_lines = [
        ("empty", "pack bad @1.0.0\nallow key \"\"\n"),
        ("len65", &format!("pack bad @1.0.0\nallow key \"{len65}\"\n")),
        ("upper", "pack bad @1.0.0\nallow key \"ApiKey\"\n"),
        ("chinese", "pack bad @1.0.0\nallow key \"密钥\"\n"),
        ("space", "pack bad @1.0.0\nallow key \"my key\"\n"),
        ("slash", "pack bad @1.0.0\nallow key \"a/b\"\n"),
        ("lead_dash", "pack bad @1.0.0\nallow key \"-abc\"\n"),
        ("lead_under", "pack bad @1.0.0\nallow key \"_abc\"\n"),
        ("unquoted", "pack bad @1.0.0\nallow key model\n"),
        ("unknown_for", "pack bad @1.0.0\nallow key \"model\" for no_such_dep\n"),
        ("before_pack", "allow key \"model\"\npack bad @1.0.0\n"),
    ];
    for (tag, manifest) in bad_lines {
        let p = dir.join(format!("bad_{tag}"));
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("x.pack"), manifest).unwrap();
        fs::write(p.join("main.x"), "fn hi() -> I64 {\n    return 1\n}\n").unwrap();
        let r = Command::new(&x)
            .args(["check", "--json"])
            .arg(&p)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&r.stdout);
        assert!(
            out.contains("X0150"),
            "非法清单 {tag} 应报 X0150:\nstdout={out}\nstderr={}",
            String::from_utf8_lossy(&r.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

// --- KY2 & KY3: 授予范围、间接依赖、去重、0.1 无 key 行、未授予警告 X0483 ---

#[test]
fn i2_ky2_ky3_grants_lowering_and_x0483_warning() {
    let dir = temp_dir("ky2_ky3");
    let x = x_bin();

    // 构造三层包：root -> mid -> leaf
    let leaf = dir.join("leaf");
    let mid = dir.join("mid");
    let root = dir.join("root");
    for d in [&leaf, &mid, &root] {
        fs::create_dir_all(d).unwrap();
    }

    fs::write(
        leaf.join("x.pack"),
        "pack leaf @1.0.0\nallow net \"api.example.com\"\nallow key \"leaf_k\"\n",
    )
    .unwrap();
    fs::write(
        leaf.join("lib.x"),
        "use std.net\n/// 叶子联网线。\nstrand LeafNet @1 {\n    need http: net.Http@1\n    /// 工具。\n    tool ping() -> I64 {\n        return 1\n    }\n}\n",
    )
    .unwrap();

    fs::write(
        mid.join("x.pack"),
        "pack mid @1.0.0\ndepend leaf @1.0.0 from path \"../leaf\"\nallow net \"api.example.com\"\nallow key \"mid_k\"\n",
    )
    .unwrap();
    fs::write(
        mid.join("lib.x"),
        "use std.net\n/// 中间联网线。\nstrand MidNet @1 {\n    need http: net.Http@1\n    /// 工具。\n    tool ping() -> I64 {\n        return 1\n    }\n}\n",
    )
    .unwrap();

    // 1. KY3: root 授予了 net 但未授予 mid_k 与 leaf_k -> 仅报警告 X0483，x check 退出 0
    fs::write(
        root.join("x.pack"),
        "pack root @1.0.0\ndepend mid @1.0.0 from path \"../mid\"\nallow net \"api.example.com\"\nallow net \"api.example.com\" for mid\nallow net \"api.example.com\" for leaf\nallow key \"root_k\"\nallow key \"root_k\"\n",
    )
    .unwrap();
    fs::write(
        root.join("main.x"),
        r#"use std.net
/// 根联网线。
strand RootNet @1 {
    need http: net.Http@1
    /// 工具。
    tool ping() -> I64 {
        return 1
    }
}
/// 根无联网线。
strand RootPlain @1 {
    /// 工具。
    tool ok_val() -> I64 {
        return 2
    }
}
"#,
    )
    .unwrap();

    let r = Command::new(&x)
        .args(["check", "--json"])
        .arg(&root)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert_eq!(
        r.status.code(),
        Some(0),
        "只有警告时 x check 应退出 0:\nstdout={out}\nstderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert!(
        out.contains("X0483") && out.contains(r#"allow key \"mid_k\" for mid"#),
        "未授予依赖 key 应报 X0483 及可照抄提示:\n{out}"
    );

    // 2. KY2: 授予 mid 和间接依赖 leaf 后无警告；检查各线 XIR key 行与 --xir 0.1 无 key 行
    fs::write(
        root.join("x.pack"),
        "pack root @1.0.0\ndepend mid @1.0.0 from path \"../mid\"\nallow net \"api.example.com\"\nallow net \"api.example.com\" for mid\nallow net \"api.example.com\" for leaf\nallow key \"root_k\"\nallow key \"root_k\"\nallow key \"mid_k\" for mid\nallow key \"leaf_k\" for leaf\n",
    )
    .unwrap();
    let r = Command::new(&x)
        .args(["check", "--json"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(!out.contains("X0483"), "全部授予后不应有 X0483 警告:\n{out}");

    let out02 = dir.join("out02");
    let r = Command::new(&x)
        .arg("lower")
        .arg(&root)
        .arg("--out")
        .arg(&out02)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));

    let root_net = fs::read_to_string(out02.join("root.RootNet.xir")).unwrap();
    let root_plain = fs::read_to_string(out02.join("root.RootPlain.xir")).unwrap();
    let mid_net = fs::read_to_string(out02.join("mid.MidNet.xir")).unwrap();
    let leaf_net = fs::read_to_string(out02.join("leaf.LeafNet.xir")).unwrap();

    assert_eq!(
        root_net.matches("key \"root_k\"").count(),
        1,
        "重复声明只应出现一行 key"
    );
    assert!(!root_net.contains("mid_k"));
    assert!(!root_plain.contains("key \""), "无 net.Http 的线不应有 key 行");
    assert!(mid_net.contains("key \"mid_k\"") && !mid_net.contains("root_k"));
    assert!(leaf_net.contains("key \"leaf_k\"") && !leaf_net.contains("mid_k"));

    // --xir 0.1 无 key 行
    let out01 = dir.join("out01");
    let r = Command::new(&x)
        .arg("lower")
        .arg(&root)
        .args(["--xir", "0.1", "--out"])
        .arg(&out01)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let root_net_01 = fs::read_to_string(out01.join("root.RootNet.xir")).unwrap();
    assert!(!root_net_01.contains("key \""));

    let _ = fs::remove_dir_all(&dir);
}

// --- KY4: XIR key 行校验 ---

#[test]
fn i2_ky4_xir_key_line_validation() {
    let valid = r#"xir 0.2
unit "demo.K"

iface "std.net.Http" @1 {
    fn read(url: "String") -> "String"
}

strand "demo.K" @1 {
    state size 0 align 1
    need http "std.net.Http" @1
    key "model"
    weave @w frame 4 align 4
}

func @w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;
    let (u1, d1) = x_xir::check(valid);
    assert!(d1.is_empty(), "合法 key 行不应报错: {d1:?}");
    let p = x_xir::print(&u1);
    let (u2, d2) = x_xir::check(&p);
    assert!(d2.is_empty(), "打印再读入不应报错: {d2:?}");
    assert_eq!(x_xir::print(&u2), p);

    // xir 0.1 -> X1013
    let (_, d) = x_xir::check(&valid.replace("xir 0.2", "xir 0.1"));
    assert!(d.iter().any(|x| x.code == "X1013"), "0.1 应报 X1013: {d:?}");

    // 名字非法 -> X1011
    let (_, d) = x_xir::check(&valid.replace("key \"model\"", "key \"BadKey\""));
    assert!(d.iter().any(|x| x.code == "X1011"), "非法名应报 X1011: {d:?}");

    // 重复 key -> X1011
    let (_, d) = x_xir::check(&valid.replace("key \"model\"", "key \"model\"\n    key \"model\""));
    assert!(d.iter().any(|x| x.code == "X1011"), "重复 key 应报 X1011: {d:?}");

    // 无 std.net.Http -> X1011
    let (_, d) = x_xir::check(&valid.replace("    need http \"std.net.Http\" @1\n", ""));
    assert!(d.iter().any(|x| x.code == "X1011"), "无 Http 应报 X1011: {d:?}");
}

// --- KY5: 标准库 net.Request with_header / with_key / with_bearer ---

#[test]
fn i2_ky5_stdlib_request_key_helpers_and_ask_model_example() {
    let x = x_bin();

    // 1. 规范示例 spec/examples/ask_model 应通过 x test
    let ask_model = workspace_root()
        .join("spec")
        .join("examples")
        .join("ask_model");
    let r = Command::new(&x).arg("test").arg(&ask_model).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "ask_model x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // 2. 专门测 with_header（新增、大小写不敏感替换、保序、不改原请求）、with_key、with_bearer
    let dir = temp_dir("ky5");
    fs::write(dir.join("x.pack"), "pack ky5 @1.0.0\n").unwrap();
    fs::write(
        dir.join("req_test.x"),
        r#"use std.net

test "Request with_header, with_key, with_bearer" {
    const base = net.Request {
        method: net.Method.post,
        url: "https://api.example.com/v1",
        headers: [net.Header { name: "X-One", value: "1" }, net.Header { name: "X-Two", value: "2" }],
        body: "hi".bytes(),
        timeout: 5s,
    }
    const r1 = base.with_header(name: "x-one", value: "replaced").with_key(header: "x-api-key", key: "demo").with_bearer(key: "tok")

    // 原请求未被修改
    expect base.headers.len() == 2
    expect base.headers[0].value == "1"

    // r1 保留 method/url/body/timeout 与头部顺序
    expect r1.method == net.Method.post
    expect r1.url == "https://api.example.com/v1"
    expect r1.timeout == 5s
    expect r1.headers.len() == 4
    expect r1.headers[0].name == "X-Two"
    expect r1.headers[1].name == "x-one"
    expect r1.headers[1].value == "replaced"
    expect r1.headers[2].name == "x-api-key"
    expect r1.headers[2].value == "\u{1}demo\u{1}"
    expect r1.headers[3].name == "authorization"
    expect r1.headers[3].value == "Bearer \u{1}tok\u{1}"
}
"#,
    )
    .unwrap();

    let r = Command::new(&x).arg("test").arg(&dir).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "KY5 x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
