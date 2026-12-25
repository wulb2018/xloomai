//! I2 测试：由宿主保管的 key，运行时与 xhost 部分（HK1–HK17）。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use x_keys::{Keys, Secret};
use x_runtime::{Event, Runtime};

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
    let p = std::env::temp_dir().join(format!("x_tester_a_hk_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn unique_group(tag: &str) -> String {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("x-test-{tag}-{}-{n}", std::process::id())
}

/// 保证测试结束后清理临时组里所有 key。
struct GroupCleanup(String);
impl Drop for GroupCleanup {
    fn drop(&mut self) {
        if let Ok(keys) = Keys::open(&self.0) {
            if let Ok(entries) = keys.list() {
                for e in entries {
                    let _ = keys.remove(&e.name);
                }
            }
        }
    }
}

// --- HK1, HK2, HK3, HK4: 存取、地址规范化、内容校验、Debug 不泄露、并发写 ---

#[test]
fn i2_hk1_to_hk4_keys_store_validation_and_concurrency() {
    let g1 = unique_group("hk1a");
    let g2 = unique_group("hk1b");
    let _c1 = GroupCleanup(g1.clone());
    let _c2 = GroupCleanup(g2.clone());

    let k1 = Keys::open(&g1).unwrap();
    let k2 = Keys::open(&g2).unwrap();

    // HK1: 存、读、列、替换、删、组隔离
    let s1 = Secret::new("secret-val-1111".into());
    assert_eq!(format!("{s1:?}"), "***", "Secret Debug 不得输出内容");
    assert!(k1.get("alpha").unwrap().is_none());
    assert!(!k1.remove("alpha").unwrap());

    assert!(!k1.set("alpha", "API.Example.COM", &s1).unwrap());
    let (got, to) = k1.get("alpha").unwrap().expect("应读到 alpha");
    assert_eq!(got.expose(), "secret-val-1111");
    assert_eq!(to, "api.example.com:443", "地址应小写并补全 443");

    // 另一组看不到
    assert!(k2.get("alpha").unwrap().is_none());

    // 同名替换返回 true
    let s2 = Secret::new("secret-val-2222".into());
    assert!(k1.set("alpha", "[::1]", &s2).unwrap());
    let (got2, to2) = k1.get("alpha").unwrap().unwrap();
    assert_eq!(got2.expose(), "secret-val-2222");
    assert_eq!(to2, "[::1]:443");

    // HK2: 地址拒绝通配、协议、路径、端口 0、空
    for bad_addr in [
        "",
        "*.example.com",
        "https://api.example.com",
        "api.example.com/v1",
        "api.example.com:0",
    ] {
        assert!(
            k1.set("bad_a", bad_addr, &s1).is_err(),
            "非法地址 {bad_addr:?} 应拒绝"
        );
    }

    // HK3: 内容长度 8 和 1280 可以，7 和 1281 / 空格 / 换行 / 中文不行，且报错不含内容
    let ok8 = Secret::new("a".repeat(8));
    let ok1280 = Secret::new("b".repeat(1280));
    k1.set("len8", "example.com:8443", &ok8).unwrap();
    k1.set("len1280", "example.com:8443", &ok1280).unwrap();

    for bad_secret in [
        "1234567".to_string(),
        "x".repeat(1281),
        "has space123".to_string(),
        "has\nnewline".to_string(),
        "含中文的密钥1234".to_string(),
    ] {
        let err = k1
            .set("bad_s", "example.com", &Secret::new(bad_secret.clone()))
            .unwrap_err();
        assert!(
            !err.contains(&bad_secret),
            "报错不得泄露 key 内容: {err}"
        );
    }

    // HK4: 16 个线程并发写不同名字，一条不丢
    let g_conc = unique_group("hk4");
    let _c_conc = GroupCleanup(g_conc.clone());
    let mut handles = Vec::new();
    for i in 0..16 {
        let g = g_conc.clone();
        handles.push(thread::spawn(move || {
            let ks = Keys::open(&g).unwrap();
            let val = format!("concurrent-secret-{i:02}");
            ks.set(&format!("k_{i:02}"), "example.com", &Secret::new(val))
                .unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let ks = Keys::open(&g_conc).unwrap();
    assert_eq!(ks.list().unwrap().len(), 16, "并发写 16 个不同 key 不得丢失");
}

// --- HK7 & HK17: xhost key 命令与 CLI 选项校验 ---

#[test]
fn i2_hk7_hk17_xhost_key_cli_and_option_validation() {
    let xhost = bin_path("xhost");
    let group = unique_group("hk7");
    let _cleanup = GroupCleanup(group.clone());

    // 1. 从管道读第一行并去掉换行
    let mut child = Command::new(&xhost)
        .args(["key", "set", "demo", "--to", "API.Test.Local", "--group", &group])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"my-super-secret-value\r\nsecond-line-ignored\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "xhost key set 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. list 只显示名字和地址，绝不显示内容
    let list_out = Command::new(&xhost)
        .args(["key", "list", "--group", &group])
        .output()
        .unwrap();
    assert_eq!(list_out.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&list_out.stdout);
    assert!(
        txt.contains("demo") && txt.contains("api.test.local"),
        "list 输出应含名字和地址: {txt}"
    );
    assert!(!txt.contains("my-super-secret-value"), "list 不得泄露内容");

    // 3. 删除成功 -> 0；删除不存在的 -> 1；把 key 写在命令行参数里 -> 2
    let rm_ok = Command::new(&xhost)
        .args(["key", "remove", "demo", "--group", &group])
        .output()
        .unwrap();
    assert_eq!(rm_ok.status.code(), Some(0));

    let rm_miss = Command::new(&xhost)
        .args(["key", "remove", "demo", "--group", &group])
        .output()
        .unwrap();
    assert_eq!(rm_miss.status.code(), Some(1));

    let bad_cli = Command::new(&xhost)
        .args(["key", "set", "demo", "--to", "example.com", "secret-on-cmdline", "--group", &group])
        .output()
        .unwrap();
    assert_eq!(bad_cli.status.code(), Some(2), "把 key 写在命令行应退出 2");

    // 4. HK17: --allow-key / --key-group 选项格式错误
    for bad_args in [
        vec!["--allow-key", "missing_equals"],
        vec!["--allow-key", "=k1"],
        vec!["--allow-key", "app.S=BadKey"],
        vec!["--key-group", "BadGroup"],
    ] {
        let out = Command::new(&xhost).args(&bad_args).output().unwrap();
        assert!(
            !out.status.success(),
            "非法选项 {bad_args:?} 应报错"
        );
    }
}

// --- HK10, HK13, HK15: 镜像 KEY 行、拒绝发送（不发请求 + KeyRefused 事件）、占位符写坏 ---

#[test]
fn i2_hk10_hk13_hk15_runtime_key_enforcement_and_image_info() {
    let dir = temp_dir("hk_rt");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        "pack hkrt @1.0.0\nallow net \"127.0.0.1:18999\"\nallow net \"localhost:18999\"\nallow key \"k_ok\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net

/// 测试发请求带 key。
strand Client @1 {
    need http: net.Http@1

    /// 用声明过的 key 发请求到指定 URL。
    tool send_with_key(url: String, key_name: String) -> String {
        const req = net.Request {
            method: net.Method.get,
            url: url,
            headers: [],
            body: "".bytes(),
            timeout: 2s,
        }.with_key(header: "x-api-key", key: key_name)
        return match http.read(req: req) {
            ok(resp) => "ok:\{resp.status}"
            err(denied(target)) => "denied:\{target}"
            err(bad_url(_)) => "bad_url"
            err(tls) => "tls"
            err(_) => "other_err"
        }
    }

    /// 占位符写坏（未闭合 \u{1} 或空名或双占位符）。
    tool send_raw_header(url: String, val: String) -> String {
        const req = net.Request {
            method: net.Method.get,
            url: url,
            headers: [net.Header { name: "x-api-key", value: val }],
            body: "".bytes(),
            timeout: 2s,
        }
        return match http.read(req: req) {
            ok(resp) => "ok:\{resp.status}"
            err(denied(target)) => "denied:\{target}"
            err(bad_url(_)) => "bad_url"
            err(_) => "other_err"
        }
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    let r = Command::new(bin_path("x"))
        .arg("build")
        .arg(&pkg)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let xs = out.join("hkrt.Client.xs");

    let group = unique_group("hk10");
    let _cleanup = GroupCleanup(group.clone());
    let store = Keys::open(&group).unwrap();
    store
        .set("k_ok", "localhost:18999", &Secret::new("test-secret-123456".into()))
        .unwrap();

    let mut rt = Runtime::new().unwrap();
    rt.allow_net("127.0.0.1:18999").unwrap();
    rt.allow_net("localhost:18999").unwrap();
    rt.use_keys(store);
    rt.allow_key("hkrt.Client", "k_ok").unwrap();

    let id = rt.weave(&xs).unwrap();
    // HK15: image_info().keys 能读到声明的 key
    let info = rt.image_info(id).expect("image_info");
    assert_eq!(info.keys, vec!["k_ok".to_string()]);

    let tools = x_agent::Tools::bind(&rt, id).unwrap();
    let call_s = |name: &str, json_arg: &str| -> String {
        match tools.call(name, json_arg, None).unwrap() {
            x_agent::Response::Value(v) => v.as_str().unwrap().to_string(),
            _ => panic!("unexpected draft"),
        }
    };

    // HK10: http（非 https）-> denied("k_ok") + KeyRefused 事件
    let _ = rt.take_events();
    assert_eq!(
        call_s(
            "send_with_key",
            r#"{"url":"http://localhost:18999/","key_name":"k_ok"}"#
        ),
        "denied:key k_ok"
    );
    assert!(
        rt.take_events()
            .iter()
            .any(|e| matches!(e, Event::KeyRefused { .. })),
        "拒绝时应发出 KeyRefused 事件"
    );

    // HK10: 镜像未声明的 key -> denied("key undeclared")
    assert_eq!(
        call_s(
            "send_with_key",
            r#"{"url":"https://localhost:18999/","key_name":"undeclared"}"#
        ),
        "denied:key undeclared"
    );

    // HK10: localhost 与 127.0.0.1 混用 -> denied("key k_ok")
    assert_eq!(
        call_s(
            "send_with_key",
            r#"{"url":"https://127.0.0.1:18999/","key_name":"k_ok"}"#
        ),
        "denied:key k_ok"
    );

    // HK13: 占位符写坏（未闭合 / 空名 / 两个占位符）-> bad_url
    assert_eq!(
        call_s(
            "send_raw_header",
            "{\"url\":\"https://localhost:18999/\",\"val\":\"\\u0001k_ok\"}"
        ),
        "bad_url"
    );
    assert_eq!(
        call_s(
            "send_raw_header",
            "{\"url\":\"https://localhost:18999/\",\"val\":\"\\u0001\\u0001\"}"
        ),
        "bad_url"
    );
    assert_eq!(
        call_s(
            "send_raw_header",
            "{\"url\":\"https://localhost:18999/\",\"val\":\"\\u0001k_ok\\u0001 \\u0001k_ok\\u0001\"}"
        ),
        "bad_url"
    );

    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- HK6 (Linux): 102-3 新路径（~/.xloom/groups/<组>/keys 与隔离 HOME 默认组 ~/.xloom/keys）、
//     忽略 XDG_CONFIG_HOME、权限 600/700、chmod 提示、符号链接拒绝、不改动旧文件与 IDE 设置 ---

#[cfg(target_os = "linux")]
#[test]
fn i2_hk6_linux_file_permissions_and_symlink_rejection() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    // 1. 临时组：落在 $HOME/.xloom/groups/<group>/keys，目录 700、文件 600
    let group = unique_group("hk6");
    let _cleanup = GroupCleanup(group.clone());
    let ks = Keys::open(&group).unwrap();
    ks.set("k1", "example.com", &Secret::new("linux-secret-1234".into()))
        .unwrap();

    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let dir = home.join(".xloom").join("groups").join(&group);
    let file = dir.join("keys");
    assert!(file.exists(), "Linux 临时组应创建 {:?}", file);

    let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700, "新建目录权限应为 700，实际 {:o}", dir_mode);
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "新建 key 文件权限应为 600，实际 {:o}", mode);

    // 放宽权限到 644 -> 读写都拒绝且报错包含 chmod，原文件不变
    let orig_bytes = fs::read(&file).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let err = ks.get("k1").unwrap_err();
    assert!(err.contains("chmod"), "权限过宽报错应含 chmod 提示: {err}");
    assert!(ks.set("k2", "example.com", &Secret::new("another-secret-123".into())).is_err());
    assert_eq!(fs::read(&file).unwrap(), orig_bytes, "拒绝时原文件不得被改动");

    // 恢复权限 600 -> 正常
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(ks.get("k1").unwrap().unwrap().0.expose(), "linux-secret-1234");

    // 符号链接拒绝：keys 换成符号链接后读写均拒绝，指向目标不被改动
    let sym_target = temp_dir("hk6_sym_target").join("real_target");
    fs::write(&sym_target, b"untouched-target\n").unwrap();
    fs::set_permissions(&sym_target, fs::Permissions::from_mode(0o600)).unwrap();
    fs::remove_file(&file).unwrap();
    symlink(&sym_target, &file).unwrap();
    assert!(ks.get("k1").is_err(), "keys 为符号链接时读应拒绝");
    assert!(
        ks.set("k2", "example.com", &Secret::new("another-secret-123".into()))
            .is_err(),
        "keys 为符号链接时写应拒绝"
    );
    assert_eq!(
        fs::read(&sym_target).unwrap(),
        b"untouched-target\n",
        "符号链接目标文件不得被改动"
    );
    let _ = fs::remove_file(&file);
    let _ = fs::remove_dir_all(sym_target.parent().unwrap());

    drop(_cleanup);
    let _ = fs::remove_dir_all(&dir);

    // 2. 在隔离的临时 HOME 中验证默认组（$HOME/.xloom/keys）、XDG_CONFIG_HOME 不改路径、
    //    以及旧文件（$HOME/.config/xloom/keys）与 IDE 设置（$HOME/.xloom/settings.json）不受影响
    let iso = temp_dir("hk6_iso_home");
    let fake_home = iso.join("home");
    let fake_xdg = iso.join("xdg");
    fs::create_dir_all(fake_home.join(".xloom")).unwrap();
    fs::set_permissions(fake_home.join(".xloom"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir_all(fake_home.join(".config").join("xloom")).unwrap();
    fs::create_dir_all(&fake_xdg).unwrap();

    let ide_settings = fake_home.join(".xloom").join("settings.json");
    let old_keys = fake_home.join(".config").join("xloom").join("keys");
    fs::write(&ide_settings, b"{\"model\":\"keep-me\"}\n").unwrap();
    fs::write(&old_keys, b"# old-keys-untouched\n").unwrap();

    let xhost = bin_path("xhost");
    let mut child = Command::new(&xhost)
        .args(["key", "set", "def_k", "--to", "api.example.com"])
        .env("HOME", &fake_home)
        .env("XDG_CONFIG_HOME", &fake_xdg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"default-group-secret-9999\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "隔离 HOME 下默认组 xhost key set 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let def_file = fake_home.join(".xloom").join("keys");
    assert!(def_file.exists(), "默认组应落在 $HOME/.xloom/keys: {:?}", def_file);
    assert!(
        !fake_xdg.join("xloom").join("keys").exists(),
        "设了 XDG_CONFIG_HOME 也不应改路径"
    );
    let def_mode = fs::metadata(&def_file).unwrap().permissions().mode() & 0o777;
    assert_eq!(def_mode, 0o600, "默认组 keys 权限应为 600，实际 {:o}", def_mode);
    assert_eq!(
        fs::read(&ide_settings).unwrap(),
        b"{\"model\":\"keep-me\"}\n",
        "IDE settings.json 不应受影响"
    );
    assert_eq!(
        fs::read(&old_keys).unwrap(),
        b"# old-keys-untouched\n",
        "旧位置 .config/xloom/keys 不应受影响"
    );

    let _ = fs::remove_dir_all(&iso);
}
