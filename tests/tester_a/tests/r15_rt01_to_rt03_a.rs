//! 第 15 轮 rt-01（终端按需送出）、rt-02（程序文件与内存织入）、rt-03（x build --exe）验收测试。
//!
//! 依据：`tests/scope/r15-rt-01.md`、`r15-rt-02.md`、`r15-rt-03.md`。
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_r15rt_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn workspace_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn bin_path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let p = workspace_root().join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 {name}: {:?}", p);
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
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

fn read_until_contains(
    rx: &mpsc::Receiver<Vec<u8>>,
    acc: &mut Vec<u8>,
    needle: &[u8],
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    while !acc.windows(needle.len()).any(|w| w == needle) {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        match rx.recv_timeout(rem) {
            Ok(chunk) => acc.extend_from_slice(&chunk),
            Err(_) => return false,
        }
    }
    true
}

fn spawn_pipe_reader(mut stdout: std::process::ChildStdout) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    rx
}

fn dir_entries(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            out.push(e.file_name().to_string_lossy().to_string());
        }
    }
    out.sort();
    out
}

// ============================================================================
// rt-01: 终端输出按需送出（A3, A4, A5, 取消后再等, A6, A7, A8）
// ============================================================================

#[test]
fn r15_rt01_terminal_flush_and_edge_cases() {
    let dir = temp_dir("rt01");

    // --- A3 / A4: print("name? ") + read_line() 交互与一次给两行 ---
    let p_io = dir.join("prompt_pkg");
    fs::create_dir_all(&p_io).unwrap();
    fs::write(p_io.join("x.pack"), "pack promptapp @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        p_io.join("main.x"),
        r#"use std.cli

/// 交互提示测试线。
strand Main @1 {
    need term: cli.Terminal@1

    /// 两次提示并读行。
    tool run(args: List[String]) -> I64 {
        const unused = args.len()
        term.print("name? ")
        const a = term.read_line() else {
            return 1
        }
        term.print("one=\{a}\nagain? ")
        const b = term.read_line() else {
            return 2
        }
        term.print("two=\{b}\n")
        if unused < 0 {
            return 3
        }
        return 0
    }
}
"#,
    )
    .unwrap();
    let p_io_out = dir.join("prompt_out");
    build_x(&p_io, &p_io_out);
    let io_xs = p_io_out.join("promptapp.Main.xs");

    // A3: 启动后不给输入，先收到 "name? "
    let mut child = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "promptapp.Main.term",
            io_xs.to_str().unwrap(),
            "--start",
            "1.run",
            "--",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let rx = spawn_pipe_reader(child.stdout.take().unwrap());
    let mut acc = Vec::new();
    assert!(
        read_until_contains(&rx, &mut acc, b"name? ", Duration::from_secs(5)),
        "rt-01 A3 未给输入前应先收到 `name? `, 实际={:?}",
        String::from_utf8_lossy(&acc)
    );
    stdin.write_all(b"Alice\n").unwrap();
    stdin.flush().unwrap();
    assert!(
        read_until_contains(&rx, &mut acc, b"one=Alice\nagain? ", Duration::from_secs(5)),
        "rt-01 A3 送入第一行后应收到 second prompt, 实际={:?}",
        String::from_utf8_lossy(&acc)
    );
    stdin.write_all(b"Bob\n").unwrap();
    stdin.flush().unwrap();
    drop(stdin);
    let st = child.wait().unwrap();
    assert_eq!(st.code(), Some(0));
    assert!(
        read_until_contains(&rx, &mut acc, b"two=Bob\n", Duration::from_secs(5)),
        "rt-01 A3 输出不完整: {:?}",
        String::from_utf8_lossy(&acc)
    );
    assert_eq!(
        String::from_utf8_lossy(&acc),
        "name? one=Alice\nagain? two=Bob\n"
    );

    // A4: 一次给两行输入
    let mut child4 = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "promptapp.Main.term",
            io_xs.to_str().unwrap(),
            "--start",
            "1.run",
            "--",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut s = child4.stdin.take().unwrap();
        s.write_all(b"First\nSecond\n").unwrap();
    }
    let out4 = child4.wait_with_output().unwrap();
    assert_eq!(out4.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out4.stdout),
        "name? one=First\nagain? two=Second\n",
        "rt-01 A4 输出顺序或内容不对"
    );

    // --- A5 & 取消后再等输入：两根线共享终端 + within 取消后再次 read_line 前送出提示 ---
    let p_dual = dir.join("dual_pkg");
    fs::create_dir_all(&p_dual).unwrap();
    fs::write(p_dual.join("x.pack"), "pack dualterm @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        p_dual.join("main.x"),
        r#"use std.cli

/// 助手接口。
pub interface Helper @1 {
    /// 稍等后打印提示并读行。
    fn ask_b() -> String
}

/// 第二根线。
strand Peer @1 {
    need term: cli.Terminal@1
    /// 提供助手接口。
    give peer: Helper@1

    weave {
        provide peer = self
    }

    fn ask_b() -> String {
        wait 80ms
        term.print("b? ")
        return term.read_line().unwrap_or("")
    }
}

/// 主线。
strand Main @1 {
    need term: cli.Terminal@1
    need peer: Helper@1

    fn ask_a() -> String {
        term.print("a? ")
        return term.read_line().unwrap_or("")
    }

    fn try_read_pay() -> Option[String] uses pay {
        return term.read_line()
    }

    /// mode=dual 测 A5；mode=cancel 测取消后重等提示。
    tool run(args: List[String]) -> I64 uses pay {
        const mode = args.get(0).unwrap_or("dual")
        if mode == "cancel" {
            term.print("c1? ")
            const timed = pay try_read_pay() within 40ms
            const was_budget = match timed {
                err(OverBudget) => true
                ok(_) => false
            }
            if not was_budget {
                return 9
            }
            term.print("c2? ")
            const got = term.read_line().unwrap_or("")
            term.print("got=\{got}\n")
            return 0
        }
        const r = together {
            a: ask_a()
            b: peer.ask_b()
        }
        term.print("\{r.a}+\{r.b}\n")
        return 0
    }
}
"#,
    )
    .unwrap();
    let p_dual_out = dir.join("dual_out");
    build_x(&p_dual, &p_dual_out);
    let peer_xs = p_dual_out.join("dualterm.Peer.xs");
    let main_xs = p_dual_out.join("dualterm.Main.xs");

    // A5: 没给输入前应先后看到 "a? " 和 "b? "
    let mut c5 = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "dualterm.Main.term",
            "--allow-console",
            "dualterm.Peer.term",
            peer_xs.to_str().unwrap(),
            main_xs.to_str().unwrap(),
            "--start",
            "2.run",
            "--",
            "dual",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut s5 = c5.stdin.take().unwrap();
    let rx5 = spawn_pipe_reader(c5.stdout.take().unwrap());
    let mut acc5 = Vec::new();
    assert!(
        read_until_contains(&rx5, &mut acc5, b"a? ", Duration::from_secs(5)),
        "rt-01 A5 未收到 a? : {:?}",
        String::from_utf8_lossy(&acc5)
    );
    assert!(
        read_until_contains(&rx5, &mut acc5, b"b? ", Duration::from_secs(5)),
        "rt-01 A5 第二根线在等锁前未送出 b? : {:?}",
        String::from_utf8_lossy(&acc5)
    );
    s5.write_all(b"A\nB\n").unwrap();
    s5.flush().unwrap();
    drop(s5);
    let st5 = c5.wait().unwrap();
    assert_eq!(st5.code(), Some(0));
    assert!(
        read_until_contains(&rx5, &mut acc5, b"A+B\n", Duration::from_secs(5)),
        "rt-01 A5 结果不对: {:?}",
        String::from_utf8_lossy(&acc5)
    );

    // 取消后重新等未完成的读取，提示语 "c2? " 仍要先送出
    let mut cc = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "dualterm.Main.term",
            "--allow-console",
            "dualterm.Peer.term",
            peer_xs.to_str().unwrap(),
            main_xs.to_str().unwrap(),
            "--start",
            "2.run",
            "--",
            "cancel",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut sc = cc.stdin.take().unwrap();
    let rxc = spawn_pipe_reader(cc.stdout.take().unwrap());
    let mut acc_c = Vec::new();
    assert!(
        read_until_contains(&rxc, &mut acc_c, b"c1? ", Duration::from_secs(5)),
        "rt-01 cancel 未收到 c1? : {:?}",
        String::from_utf8_lossy(&acc_c)
    );
    assert!(
        read_until_contains(&rxc, &mut acc_c, b"c2? ", Duration::from_secs(5)),
        "rt-01 cancel 取消后二次读行前未送出 c2? : {:?}",
        String::from_utf8_lossy(&acc_c)
    );
    sc.write_all(b"done\n").unwrap();
    sc.flush().unwrap();
    drop(sc);
    let stc = cc.wait().unwrap();
    assert_eq!(stc.code(), Some(0));
    assert!(
        read_until_contains(&rxc, &mut acc_c, b"got=done\n", Duration::from_secs(5)),
        "rt-01 cancel 输出不对: {:?}",
        String::from_utf8_lossy(&acc_c)
    );

    // --- A6 & A7: examples/pick 管道早关 + 空输入/无换行/CRLF ---
    let pick_dir = workspace_root().join("examples").join("pick");
    let pick_out = dir.join("pick_out");
    build_x(&pick_dir, &pick_out);
    let pick_xs = pick_out.join("pick.Main.xs");

    // A6: 大量输出接到只读一行就关的一方 -> 退出 0、无 stderr、不挂住
    let mut c6 = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "pick.Main.term",
            pick_xs.to_str().unwrap(),
            "--start",
            "1.main",
            "--",
            "cat",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut s6_in = c6.stdin.take().unwrap();
    let mut s6_out = c6.stdout.take().unwrap();
    let feeder = thread::spawn(move || {
        let block = "cat line 0123456789\n".repeat(500);
        for _ in 0..80 {
            if s6_in.write_all(block.as_bytes()).is_err() {
                break;
            }
        }
    });
    let mut one_line = Vec::new();
    let mut b = [0u8; 1];
    while s6_out.read(&mut b).unwrap_or(0) == 1 {
        one_line.push(b[0]);
        if b[0] == b'\n' {
            break;
        }
    }
    assert_eq!(String::from_utf8_lossy(&one_line), "cat line 0123456789\n");
    drop(s6_out); // 立即关掉输出管道
    let _ = feeder.join();
    let out6 = c6.wait_with_output().unwrap();
    assert_eq!(
        out6.status.code(),
        Some(0),
        "rt-01 A6 管道提前关闭应退出 0，stderr={}",
        String::from_utf8_lossy(&out6.stderr)
    );
    assert!(
        out6.stderr.is_empty(),
        "rt-01 A6 不应有 stderr: {}",
        String::from_utf8_lossy(&out6.stderr)
    );

    // A7: 空输入 / 末行无换行 / CRLF
    for (label, input, want_code, want_out) in [
        ("empty", &b""[..], 1, ""),
        ("no_nl", &b"cat"[..], 0, "cat\n"),
        ("crlf", &b"cat\r\ndog\r\ncat\r\n"[..], 0, "cat\ncat\n"),
    ] {
        let mut c7 = Command::new(bin_path("xhost"))
            .args([
                "--allow-console",
                "pick.Main.term",
                pick_xs.to_str().unwrap(),
                "--start",
                "1.main",
                "--",
                "cat",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            let mut s7 = c7.stdin.take().unwrap();
            let _ = s7.write_all(input);
        }
        let o7 = c7.wait_with_output().unwrap();
        assert_eq!(
            o7.status.code(),
            Some(want_code),
            "rt-01 A7 {label} 退出码不对，stderr={}",
            String::from_utf8_lossy(&o7.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&o7.stdout),
            want_out,
            "rt-01 A7 {label} 输出不对"
        );
        assert!(o7.stderr.is_empty());
    }

    // A8: runtime/README.md 不再有四处旧中文报错
    let readme = fs::read_to_string(workspace_root().join("runtime").join("README.md")).unwrap();
    for old in ["读不出存过", "接不上：", "数据没能存盘", "正被另一个宿主"] {
        assert!(
            !readme.contains(old),
            "rt-01 A8 runtime/README.md 不应残留旧中文 `{old}`"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// rt-02: 程序文件与内存织入（A1–A9, A12）
// ============================================================================

#[test]
fn r15_rt02_program_file_and_damage_checks() {
    let dir = temp_dir("rt02");
    let exe_suffix = std::env::consts::EXE_SUFFIX;

    // 1) A1: x build examples/pick --exe，复制到空目录改名 hello.exe，清 PATH 运行
    let pick_dir = workspace_root().join("examples").join("pick");
    let built_pick = dir.join("build_out").join("pick");
    fs::create_dir_all(built_pick.parent().unwrap()).unwrap();
    let r_build = Command::new(bin_path("x"))
        .args([
            "build",
            pick_dir.to_str().unwrap(),
            "--exe",
            built_pick.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        r_build.status.code(),
        Some(0),
        "x build pick --exe 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_build.stdout),
        String::from_utf8_lossy(&r_build.stderr)
    );
    let actual_pick = dir.join("build_out").join(format!("pick{exe_suffix}"));
    assert!(actual_pick.exists(), "应自动补全扩展名: {:?}", actual_pick);

    let solo_dir = dir.join("solo");
    fs::create_dir_all(&solo_dir).unwrap();
    let hello_exe = solo_dir.join(format!("hello{exe_suffix}"));
    fs::copy(&actual_pick, &hello_exe).unwrap();

    let mut c_hello = Command::new(&hello_exe)
        .arg("cat")
        .env("PATH", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut s = c_hello.stdin.take().unwrap();
        s.write_all(b"cat one\ndog\na cat two\n").unwrap();
    }
    let o_hello = c_hello.wait_with_output().unwrap();
    assert_eq!(o_hello.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&o_hello.stdout),
        "cat one\na cat two\n"
    );

    // 2) A2 + A3 + A12: 参数原样、运行中不建临时文件/目录、坏 TMP/TEMP 也能运行
    let arg_pkg = dir.join("arg_pkg");
    fs::create_dir_all(&arg_pkg).unwrap();
    fs::write(arg_pkg.join("x.pack"), "pack argdemo @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        arg_pkg.join("main.x"),
        r#"use std.cli

/// 参数与等待测试线。
strand Main @1 {
    need term: cli.Terminal@1

    /// 原样打印所有参数；若首参为 wait_mode 则先提示并等一行。
    tool run(args: List[String]) -> I64 {
        if args.get(0) == some("wait_mode") {
            term.print("ready? ")
            const line = term.read_line().unwrap_or("")
            term.print("got=\{line}\n")
            return 0
        }
        for a in args {
            term.print("[\{a}]\n")
        }
        return 0
    }
}
"#,
    )
    .unwrap();
    let arg_dir = dir.join("arg_run");
    fs::create_dir_all(&arg_dir).unwrap();
    let arg_exe = arg_dir.join(format!("argdemo{exe_suffix}"));
    let rb2 = Command::new(bin_path("x"))
        .args([
            "build",
            arg_pkg.to_str().unwrap(),
            "--exe",
            arg_exe.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(rb2.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&rb2.stderr));

    // A2: 所有参数原样交给程序
    let o_a2 = Command::new(&arg_exe)
        .args(["--help", "--version", "key", "--allow-read", "x", "--", "", "a b"])
        .output()
        .unwrap();
    assert_eq!(o_a2.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&o_a2.stdout),
        "[--help]\n[--version]\n[key]\n[--allow-read]\n[x]\n[--]\n[]\n[a b]\n",
        "rt-02 A2 参数未原样到达程序"
    );

    // A3: 运行前、运行中（等输入）、运行后，程序目录和隔离 TMP/TEMP 均无新增文件或目录
    let iso_tmp = dir.join("iso_tmp");
    fs::create_dir_all(&iso_tmp).unwrap();
    let before_prog = dir_entries(&arg_dir);
    let before_tmp = dir_entries(&iso_tmp);
    assert!(before_tmp.is_empty());

    let mut c3 = Command::new(&arg_exe)
        .arg("wait_mode")
        .env("TMP", &iso_tmp)
        .env("TEMP", &iso_tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut s3 = c3.stdin.take().unwrap();
    let rx3 = spawn_pipe_reader(c3.stdout.take().unwrap());
    let mut acc3 = Vec::new();
    assert!(read_until_contains(&rx3, &mut acc3, b"ready? ", Duration::from_secs(5)));
    assert_eq!(dir_entries(&arg_dir), before_prog, "rt-02 A3 运行中程序目录不应多文件");
    assert_eq!(dir_entries(&iso_tmp), before_tmp, "rt-02 A3 运行中临时目录不应多文件或空目录");
    s3.write_all(b"ok\n").unwrap();
    drop(s3);
    assert_eq!(c3.wait().unwrap().code(), Some(0));
    assert_eq!(dir_entries(&arg_dir), before_prog);
    assert_eq!(dir_entries(&iso_tmp), before_tmp);

    // A12: TMP、TEMP（以及 Linux 上的 TMPDIR）指向不存在的路径也能照常运行
    let bad_tmp = if cfg!(windows) {
        r"Q:\nonexistent_x_tmp_dir"
    } else {
        "/nonexistent_x_tmp_dir/sub"
    };
    let o_a12 = Command::new(&arg_exe)
        .arg("hello")
        .env("TMP", bad_tmp)
        .env("TEMP", bad_tmp)
        .env("TMPDIR", bad_tmp)
        .output()
        .unwrap();
    assert_eq!(
        o_a12.status.code(),
        Some(0),
        "rt-02 A12 坏 TMP/TEMP 仍应运行: stderr={}",
        String::from_utf8_lossy(&o_a12.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&o_a12.stdout), "[hello]\n");

    // 3) A4 & A5: 改坏内容（校验和错）、改坏 size（尾部无效）、版本改 2（版本太新），均退出 2 且不退回普通 xhost
    let raw_bytes = fs::read(&hello_exe).unwrap();
    let exe_perms = fs::metadata(&hello_exe).unwrap().permissions();
    let len = raw_bytes.len();
    assert!(len > 256);

    // A4: 翻转尾部之前 payload 中的一个字节
    let mut bad_cs = raw_bytes.clone();
    bad_cs[len - 120] ^= 0x01;
    let bad_cs_path = dir.join("bad_cs").join(format!("hello{exe_suffix}"));
    fs::create_dir_all(bad_cs_path.parent().unwrap()).unwrap();
    fs::write(&bad_cs_path, &bad_cs).unwrap();
    fs::set_permissions(&bad_cs_path, exe_perms.clone()).unwrap();
    let o_a4 = Command::new(&bad_cs_path).arg("--version").output().unwrap();
    assert_eq!(o_a4.status.code(), Some(2), "rt-02 A4 应退出 2");
    let err_a4 = String::from_utf8_lossy(&o_a4.stderr);
    assert!(
        err_a4.contains("hello: this program file is damaged (the checksum does not match); get a new copy"),
        "rt-02 A4 错误信息不对: {err_a4}"
    );

    // A5a: 改坏尾部 size（64 字节尾记录中的偏移 +8..+16，即倒数 56 字节处）
    let mut bad_sz = raw_bytes.clone();
    bad_sz[len - 56] ^= 0xFF;
    let bad_sz_path = dir.join("bad_sz").join(format!("hello{exe_suffix}"));
    fs::create_dir_all(bad_sz_path.parent().unwrap()).unwrap();
    fs::write(&bad_sz_path, &bad_sz).unwrap();
    fs::set_permissions(&bad_sz_path, exe_perms.clone()).unwrap();
    let o_a5a = Command::new(&bad_sz_path).arg("--version").output().unwrap();
    assert_eq!(o_a5a.status.code(), Some(2), "rt-02 A5(size) 应退出 2");
    let err_a5a = String::from_utf8_lossy(&o_a5a.stderr);
    assert!(
        err_a5a.contains("its end record is not valid"),
        "rt-02 A5(size) 报错不对: {err_a5a}"
    );

    // A5b: 版本改成 2（尾记录最后 64 字节中版本字段在倒数 36 字节处，u32 little-endian）
    // 先定位 "XPRG" 魔数（在尾记录最后 64 字节开头或末尾）来稳妥修改版本字段
    let tail = &raw_bytes[len - 64..];
    let mut bad_ver = raw_bytes.clone();
    // 魔数在 tail[0..8] 或 tail[56..64]，版本 u32=1；在 tail 里找唯一的 version=1 字段
    // 按 rt-02 work.md A5：倒数 36 字节处是 version（offset 28..32 in 64-byte trailer）
    let ver_offset = len - 36;
    assert_eq!(
        u32::from_le_bytes([tail[28], tail[29], tail[30], tail[31]]),
        1,
        "尾记录偏移 28 应为版本 1: {tail:?}"
    );
    bad_ver[ver_offset..ver_offset + 4].copy_from_slice(&2u32.to_le_bytes());
    let bad_ver_path = dir.join("bad_ver").join(format!("hello{exe_suffix}"));
    fs::create_dir_all(bad_ver_path.parent().unwrap()).unwrap();
    fs::write(&bad_ver_path, &bad_ver).unwrap();
    fs::set_permissions(&bad_ver_path, exe_perms).unwrap();
    let o_a5b = Command::new(&bad_ver_path).arg("--version").output().unwrap();
    assert_eq!(o_a5b.status.code(), Some(2), "rt-02 A5(ver) 应退出 2");
    let err_a5b = String::from_utf8_lossy(&o_a5b.stderr);
    assert!(
        err_a5b.contains("it was made by a newer version of X"),
        "rt-02 A5(ver) 报错不对: {err_a5b}"
    );

    // 4) A6: --state {data} 与 keep 两次运行 + 缺失数据目录环境变量报退出 1
    let state_pkg = dir.join("state_pkg");
    fs::create_dir_all(&state_pkg).unwrap();
    fs::write(state_pkg.join("x.pack"), "pack keepdemo @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        state_pkg.join("main.x"),
        r#"/// 持久化计数线。
strand Main @1 {
    keep n: I64 @1 = 0

    /// 每次加一并返回。
    tool run(args: List[String]) -> I64 {
        const unused = args.len()
        set n = n + 1
        if unused < 0 {
            return 99
        }
        return n
    }
}
"#,
    )
    .unwrap();
    let state_exe = dir.join("state_out").join(format!("keepdemo{exe_suffix}"));
    fs::create_dir_all(state_exe.parent().unwrap()).unwrap();
    let rb_st = Command::new(bin_path("x"))
        .args([
            "build",
            state_pkg.to_str().unwrap(),
            "--exe",
            state_exe.to_str().unwrap(),
            "--state",
            "{data}",
        ])
        .output()
        .unwrap();
    assert_eq!(rb_st.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&rb_st.stderr));

    let fake_appdata = dir.join("fake_localappdata");
    fs::create_dir_all(&fake_appdata).unwrap();
    let data_env_key = if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_DATA_HOME" };
    let r_st1 = Command::new(&state_exe)
        .env(data_env_key, &fake_appdata)
        .output()
        .unwrap();
    assert_eq!(r_st1.status.code(), Some(1), "rt-02 A6 首次应返回 1: stderr={}", String::from_utf8_lossy(&r_st1.stderr));
    let r_st2 = Command::new(&state_exe)
        .env(data_env_key, &fake_appdata)
        .output()
        .unwrap();
    assert_eq!(r_st2.status.code(), Some(2), "rt-02 A6 第二次应接续返回 2: stderr={}", String::from_utf8_lossy(&r_st2.stderr));
    assert!(
        fake_appdata.join("keepdemo").is_dir(),
        "rt-02 A6 应在 {data_env_key} 下以清单名建目录"
    );

    let mut noenv_cmd = Command::new(&state_exe);
    let expected_missing = if cfg!(windows) {
        noenv_cmd.env_remove("LOCALAPPDATA");
        "LOCALAPPDATA is not set"
    } else {
        noenv_cmd.env_remove("XDG_DATA_HOME").env_remove("HOME");
        "HOME is not set"
    };
    let r_noenv = noenv_cmd.output().unwrap();
    assert_eq!(r_noenv.status.code(), Some(1), "rt-02 A6 缺数据目录环境变量应退出 1");
    assert!(
        String::from_utf8_lossy(&r_noenv.stderr).contains(expected_missing),
        "rt-02 A6 缺环境变量错误文字不对: {}",
        String::from_utf8_lossy(&r_noenv.stderr)
    );

    // 5) A7: --allow-read 线.键={exe}/data 从别的目录启动也能读到旁边文件
    let read_pkg = dir.join("read_pkg");
    fs::create_dir_all(&read_pkg).unwrap();
    fs::write(read_pkg.join("x.pack"), "pack readdemo @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        read_pkg.join("main.x"),
        r#"use std.cli
use std.fs

/// 读文件测试线。
strand Main @1 {
    need term: cli.Terminal@1
    need files: fs.Folder@1

    /// 读取 sample.txt 并打印。
    tool run(args: List[String]) -> I64 {
        const unused = args.len()
        match files.read_text("sample.txt") {
            ok(txt) => {
                term.print(txt)
            }
            err(_) => {
                return 2
            }
        }
        if unused < 0 {
            return 3
        }
        return 0
    }
}
"#,
    )
    .unwrap();
    let read_run_dir = dir.join("read_run");
    fs::create_dir_all(read_run_dir.join("data")).unwrap();
    fs::write(read_run_dir.join("data").join("sample.txt"), "sibling-content").unwrap();
    let read_exe = read_run_dir.join(format!("readdemo{exe_suffix}"));
    let rb_rd = Command::new(bin_path("x"))
        .args([
            "build",
            read_pkg.to_str().unwrap(),
            "--exe",
            read_exe.to_str().unwrap(),
            "--allow-read",
            "readdemo.Main.files={exe}/data",
        ])
        .output()
        .unwrap();
    assert_eq!(rb_rd.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&rb_rd.stderr));
    let other_cwd = dir.join("other_cwd");
    fs::create_dir_all(&other_cwd).unwrap();
    let o_a7 = Command::new(&read_exe)
        .current_dir(&other_cwd)
        .output()
        .unwrap();
    assert_eq!(o_a7.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&o_a7.stderr));
    assert_eq!(String::from_utf8_lossy(&o_a7.stdout), "sibling-content");

    // 6) A8: 除以 0 报 `hello: ... broke:` 且不含 xhost，带行号；缺依赖不提示 --allow-
    let div_pkg = dir.join("div_pkg");
    fs::create_dir_all(&div_pkg).unwrap();
    fs::write(div_pkg.join("x.pack"), "pack divdemo @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        div_pkg.join("main.x"),
        r#"/// 除零测试线。
strand Main @1 {
    /// 触发除以 0。
    tool run(args: List[String]) -> I64 {
        const z = args.len()
        return 10 / z
    }
}
"#,
    )
    .unwrap();
    let div_exe = dir.join("div_out").join(format!("boom{exe_suffix}"));
    fs::create_dir_all(div_exe.parent().unwrap()).unwrap();
    let rb_div = Command::new(bin_path("x"))
        .args([
            "build",
            div_pkg.to_str().unwrap(),
            "--exe",
            div_exe.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(rb_div.status.code(), Some(0));
    let o_a8 = Command::new(&div_exe).output().unwrap();
    assert_eq!(o_a8.status.code(), Some(1));
    let err_a8 = String::from_utf8_lossy(&o_a8.stderr);
    assert!(err_a8.contains("boom: divdemo.Main broke:"), "rt-02 A8 应带程序名和线名: {err_a8}");
    assert!(err_a8.contains("main.x:6:"), "rt-02 A8 应带文件名与行号: {err_a8}");
    assert!(!err_a8.contains("xhost"), "rt-02 A8 不应含 xhost 字样: {err_a8}");

    // 缺依赖不提示 --allow-
    let unallowed_exe = dir.join("unallowed_out").join(format!("nofs{exe_suffix}"));
    fs::create_dir_all(unallowed_exe.parent().unwrap()).unwrap();
    let rb_un = Command::new(bin_path("x"))
        .args([
            "build",
            read_pkg.to_str().unwrap(),
            "--exe",
            unallowed_exe.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(rb_un.status.code(), Some(0));
    let o_un = Command::new(&unallowed_exe).output().unwrap();
    assert_ne!(o_un.status.code(), Some(0));
    let err_un = String::from_utf8_lossy(&o_un.stderr);
    assert!(err_un.contains("nofs:"), "缺依赖应以程序名开头: {err_un}");
    assert!(!err_un.contains("--allow-"), "程序文件缺依赖不应提示 --allow-: {err_un}");
    assert!(!err_un.contains("xhost"), "程序文件缺依赖不应出现 xhost: {err_un}");

    // 7) A9: 普通 xhost --version / -h / key -h 正常
    for args in [&["--version"][..], &["-h"][..], &["key", "-h"][..]] {
        let o = Command::new(bin_path("xhost")).args(args).output().unwrap();
        assert_eq!(o.status.code(), Some(0), "rt-02 A9 xhost {args:?} 失败");
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// rt-03: x build --exe 全套验收（A1–A10）
// ============================================================================

#[test]
fn r15_rt03_build_exe_options_errors_json_licenses_and_paths() {
    let dir = temp_dir("rt03");
    let exe_suffix = std::env::consts::EXE_SUFFIX;
    let pick_dir = workspace_root().join("examples").join("pick");

    // 隔离的 TMP/TEMP 用于核查无残留
    let iso_tmp = dir.join("iso_tmp");
    fs::create_dir_all(&iso_tmp).unwrap();

    // --- A2: 所有报错场景，退出码 2，无输出文件，临时目录无残留 ---
    let no_start_pkg = dir.join("no_start");
    fs::create_dir_all(&no_start_pkg).unwrap();
    fs::write(no_start_pkg.join("x.pack"), "pack nostart @1.0.0\n").unwrap();
    fs::write(no_start_pkg.join("main.x"), "fn hi() -> I64 {\n    return 1\n}\n").unwrap();

    let single_x = no_start_pkg.join("main.x");
    let dummy_out = dir.join("should_not_exist.exe");
    let error_cases: Vec<(&str, Vec<String>, &str)> = vec![
        (
            "no_start",
            vec!["build".into(), no_start_pkg.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into()],
            "--exe needs a command-line program",
        ),
        (
            "multi_paths",
            vec!["build".into(), pick_dir.to_string_lossy().into(), no_start_pkg.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into()],
            "--exe takes one package directory",
        ),
        (
            "single_file",
            vec!["build".into(), single_x.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into()],
            "--exe takes one package directory",
        ),
        (
            "with_out",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--out".into(), dir.join("o").to_string_lossy().into()],
            "--exe and --out cannot be used together",
        ),
        (
            "with_xir",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--xir".into(), "0.2".into()],
            "--exe and --xir cannot be used together",
        ),
        (
            "allow_without_exe",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--allow-read".into(), "a.b=c".into()],
            "--allow-read only goes with --exe",
        ),
        (
            "versions",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--versions".into(), "v".into()],
            "--versions cannot be used in a program file",
        ),
        (
            "allow_manage",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--allow-manage".into(), "x".into()],
            "--allow-manage cannot be used in a program file",
        ),
        (
            "allow_reweave",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--allow-reweave".into(), "x".into()],
            "--allow-reweave cannot be used in a program file",
        ),
        (
            "allow_insert",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--allow-insert".into(), "x".into()],
            "--allow-insert cannot be used in a program file",
        ),
        (
            "allow_project",
            vec!["build".into(), pick_dir.to_string_lossy().into(), "--exe".into(), dummy_out.to_string_lossy().into(), "--allow-project".into(), "x".into()],
            "--allow-project cannot be used in a program file",
        ),
    ];

    for (tag, args, want) in &error_cases {
        let r = Command::new(bin_path("x"))
            .args(args)
            .env("TMP", &iso_tmp)
            .env("TEMP", &iso_tmp)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert_eq!(r.status.code(), Some(2), "rt-03 A2 {tag} 应退出 2: stderr={err}");
        assert!(err.contains(want), "rt-03 A2 {tag} 应含 `{want}`, 实际={err}");
        assert!(!dummy_out.exists(), "rt-03 A2 {tag} 不应生成输出文件");
        assert!(dir_entries(&iso_tmp).is_empty(), "rt-03 A2 {tag} 临时目录不应有残留");
    }

    // A2: 旁边没有 xhost -> 退出 2
    let solo_x_dir = dir.join("solo_x");
    fs::create_dir_all(&solo_x_dir).unwrap();
    let copied_x = solo_x_dir.join(format!("x{exe_suffix}"));
    fs::copy(bin_path("x"), &copied_x).unwrap();
    let r_nohost = Command::new(&copied_x)
        .args(["build", pick_dir.to_str().unwrap(), "--exe", dummy_out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_nohost.status.code(), Some(2), "rt-03 A2 缺 xhost 应退出 2");
    assert!(!dummy_out.exists());

    // --- A3: 覆盖已有文件 + 运行中写入受阻报 cannot write 且旧文件完好 ---
    let busy_exe = dir.join(format!("busy{exe_suffix}"));
    let r_b1 = Command::new(bin_path("x"))
        .args(["build", pick_dir.to_str().unwrap(), "--exe", busy_exe.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_b1.status.code(), Some(0));
    let before_bytes = fs::read(&busy_exe).unwrap();
    // 覆盖同名文件
    let r_b2 = Command::new(bin_path("x"))
        .args(["build", pick_dir.to_str().unwrap(), "--exe", busy_exe.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_b2.status.code(), Some(0));
    // 运行中覆盖（Windows 锁住可执行文件；Linux/Unix 用 rename 替换，旧进程继续跑完）
    let mut running = Command::new(&busy_exe)
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(80));
    let r_busy = Command::new(bin_path("x"))
        .args(["build", pick_dir.to_str().unwrap(), "--exe", busy_exe.to_str().unwrap()])
        .output()
        .unwrap();
    if cfg!(windows) {
        assert_eq!(r_busy.status.code(), Some(2), "rt-03 A3 Windows 运行中覆盖应退出 2");
        let err_busy = String::from_utf8_lossy(&r_busy.stderr);
        assert!(err_busy.contains("cannot write"), "rt-03 A3 应报 cannot write: {err_busy}");
    } else {
        assert_eq!(
            r_busy.status.code(),
            Some(0),
            "linux-03 A6 Linux 运行中替换应退出 0: stderr={}",
            String::from_utf8_lossy(&r_busy.stderr)
        );
    }
    {
        let mut s = running.stdin.take().unwrap();
        s.write_all(b"cat ok\n").unwrap();
    }
    let out_run = running.wait_with_output().unwrap();
    assert_eq!(
        out_run.status.code(),
        Some(0),
        "rt-03 A3 旧进程应退出 0: stdout={} stderr={}",
        String::from_utf8_lossy(&out_run.stdout),
        String::from_utf8_lossy(&out_run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out_run.stdout), "cat ok\n");
    if cfg!(windows) {
        assert_eq!(fs::read(&busy_exe).unwrap(), before_bytes, "rt-03 A3 写入失败后旧文件必须完好");
    } else {
        let mut after_run = Command::new(&busy_exe)
            .arg("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            let mut s = after_run.stdin.take().unwrap();
            s.write_all(b"new cat ok\n").unwrap();
        }
        let out_after = after_run.wait_with_output().unwrap();
        assert_eq!(
            out_after.status.code(),
            Some(0),
            "linux-03 A6 替换后的新程序应退出 0: stdout={} stderr={}",
            String::from_utf8_lossy(&out_after.stdout),
            String::from_utf8_lossy(&out_after.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out_after.stdout), "new cat ok\n");
    }

    // --- A4: 读目录包：未放行提示 / {exe}/data 无绝对路径提醒 / 绝对路径提醒 ---
    let rf_pkg = dir.join("rf_pkg");
    fs::create_dir_all(&rf_pkg).unwrap();
    fs::write(rf_pkg.join("x.pack"), "pack rfapp @1.0.0\nstart Main.run\n").unwrap();
    fs::write(
        rf_pkg.join("main.x"),
        r#"use std.cli
use std.fs

/// 读目录线。
strand Main @1 {
    need term: cli.Terminal@1
    need files: fs.Folder@1

    /// 读取并输出。
    tool run(args: List[String]) -> I64 {
        const unused = args.len()
        match files.read_text("f.txt") {
            ok(t) => {
                term.print(t)
            }
            err(_) => {
                return 2
            }
        }
        if unused < 0 {
            return 3
        }
        return 0
    }
}
"#,
    )
    .unwrap();
    let rf_un = dir.join(format!("rf_un{exe_suffix}"));
    let r_rf1 = Command::new(bin_path("x"))
        .args(["build", rf_pkg.to_str().unwrap(), "--exe", rf_un.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_rf1.status.code(), Some(0));
    assert!(rf_un.exists());
    let err_rf1 = String::from_utf8_lossy(&r_rf1.stderr);
    assert!(
        err_rf1.contains("this program also needs the following, which does not work until it is allowed; to allow it add:"),
        "rt-03 A4 未放行首行不对: {err_rf1}"
    );
    assert!(err_rf1.contains("--allow-read"), "rt-03 A4 应列出 --allow-read: {err_rf1}");

    let rf_abs_dir = dir.join("abs_data");
    fs::create_dir_all(&rf_abs_dir).unwrap();
    fs::write(rf_abs_dir.join("f.txt"), "abs-ok").unwrap();
    let rf_abs_exe = dir.join(format!("rf_abs{exe_suffix}"));
    let r_rf3 = Command::new(bin_path("x"))
        .args([
            "build",
            rf_pkg.to_str().unwrap(),
            "--exe",
            rf_abs_exe.to_str().unwrap(),
            "--allow-read",
            &format!("rfapp.Main.files={}", rf_abs_dir.to_string_lossy()),
        ])
        .output()
        .unwrap();
    assert_eq!(r_rf3.status.code(), Some(0));
    let err_rf3 = String::from_utf8_lossy(&r_rf3.stderr);
    assert!(
        err_rf3.contains("is a path on this computer; the program looks for the same path where it runs"),
        "rt-03 A4 绝对路径应有提醒: {err_rf3}"
    );
    // 而 {exe}/data 不应报本机路径提醒
    let rf_rel_exe = dir.join(format!("rf_rel{exe_suffix}"));
    let r_rf2 = Command::new(bin_path("x"))
        .args([
            "build",
            rf_pkg.to_str().unwrap(),
            "--exe",
            rf_rel_exe.to_str().unwrap(),
            "--allow-read",
            "rfapp.Main.files={exe}/data",
        ])
        .output()
        .unwrap();
    assert_eq!(r_rf2.status.code(), Some(0));
    assert!(
        !String::from_utf8_lossy(&r_rf2.stderr).contains("is a path on this computer"),
        "rt-03 A4 {{exe}}/data 不应报绝对路径提醒"
    );

    // --- A5: 源码有错 -> 退出 1 且不生成文件 ---
    let broken_pkg = dir.join("broken_pkg");
    fs::create_dir_all(&broken_pkg).unwrap();
    fs::write(broken_pkg.join("x.pack"), "pack brokenapp @1.0.0\nstart Main.run\n").unwrap();
    fs::write(broken_pkg.join("main.x"), "strand Main @1 {\n    ???\n}\n").unwrap();
    let broken_out = dir.join(format!("broken{exe_suffix}"));
    let r_a5 = Command::new(bin_path("x"))
        .args(["build", broken_pkg.to_str().unwrap(), "--exe", broken_out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_a5.status.code(), Some(1), "rt-03 A5 源码有错应退出 1");
    assert!(!broken_out.exists(), "rt-03 A5 不应生成成品");

    // --- A6 & A7: --json、licenses/ 合并与移除、名字带点不补 .exe ---
    let lic_bin_dir = dir.join("lic_bin");
    fs::create_dir_all(lic_bin_dir.join("licenses")).unwrap();
    let lic_x = lic_bin_dir.join(format!("x{exe_suffix}"));
    let lic_host = lic_bin_dir.join(format!("xhost{exe_suffix}"));
    fs::copy(bin_path("x"), &lic_x).unwrap();
    fs::copy(bin_path("xhost"), &lic_host).unwrap();
    fs::write(lic_bin_dir.join("licenses").join("b.txt"), "B-NOTICE\n").unwrap();
    fs::write(lic_bin_dir.join("licenses").join("a.txt"), "A-NOTICE\n").unwrap();

    let lic_exe = dir.join("lic_out").join(format!("marked{exe_suffix}"));
    fs::create_dir_all(lic_exe.parent().unwrap()).unwrap();
    let r_a7_with = Command::new(&lic_x)
        .args([
            "build",
            pick_dir.to_str().unwrap(),
            "--exe",
            lic_exe.to_str().unwrap(),
            "--allow-console",
            "pick.Main.term",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(r_a7_with.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r_a7_with.stderr));
    let j_with: Value = serde_json::from_str(String::from_utf8_lossy(&r_a7_with.stdout).trim())
        .expect("rt-03 A6 --json 应为单行合法 JSON");
    assert_eq!(j_with["size"].as_u64(), Some(fs::metadata(&lic_exe).unwrap().len()));
    assert_eq!(j_with["needs"].as_array().map(|a| a.len()), Some(0));
    let opts = j_with["options"].as_array().unwrap();
    assert_eq!(
        opts.iter().filter(|v| v.as_str() == Some("--allow-console")).count(),
        1,
        "rt-03 A6 显式给 --allow-console 不应重复: {j_with}"
    );
    let lic_txt_path = dir.join("lic_out").join("marked-licenses.txt");
    assert!(lic_txt_path.exists(), "rt-03 A7 应生成 marked-licenses.txt");
    assert!(j_with["licenses"].as_str().unwrap_or("").ends_with("marked-licenses.txt"));
    let lic_body = fs::read_to_string(&lic_txt_path).unwrap();
    let pos_a = lic_body.find("===== a.txt =====").expect("缺 a.txt 标题");
    let pos_b = lic_body.find("===== b.txt =====").expect("缺 b.txt 标题");
    assert!(pos_a < pos_b, "rt-03 A7 许可文件应按文件名排序");
    assert!(lic_body.contains("A-NOTICE") && lic_body.contains("B-NOTICE"));

    // 移走 licenses/
    fs::remove_dir_all(lic_bin_dir.join("licenses")).unwrap();
    let nolic_exe = dir.join("lic_out").join(format!("without{exe_suffix}"));
    let r_a7_no = Command::new(&lic_x)
        .args([
            "build",
            pick_dir.to_str().unwrap(),
            "--exe",
            nolic_exe.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(r_a7_no.status.code(), Some(0));
    let j_no: Value = serde_json::from_str(String::from_utf8_lossy(&r_a7_no.stdout).trim()).unwrap();
    assert!(j_no["licenses"].is_null(), "rt-03 A7 无 licenses/ 时应为 null: {j_no}");
    assert!(!dir.join("lic_out").join("without-licenses.txt").exists());
    assert!(
        String::from_utf8_lossy(&r_a7_no.stderr).contains("tools/release/licenses.sh"),
        "rt-03 A7 无 licenses/ 应提醒自行补充"
    );

    // 名字带点（如 tool-1.2）不补 .exe（审查备注）
    let dotted = dir.join("lic_out").join("tool-1.2");
    let r_dot = Command::new(bin_path("x"))
        .args(["build", pick_dir.to_str().unwrap(), "--exe", dotted.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_dot.status.code(), Some(0));
    assert!(dotted.exists(), "名字带点时不应自动补 .exe");

    // --- A9: 同目录连做两次不同名字 -> 逐字节相同 ---
    let dup1 = dir.join(format!("dup_one{exe_suffix}"));
    let dup2 = dir.join(format!("dup_two{exe_suffix}"));
    assert_eq!(
        Command::new(bin_path("x"))
            .args(["build", pick_dir.to_str().unwrap(), "--exe", dup1.to_str().unwrap()])
            .status()
            .unwrap()
            .code(),
        Some(0)
    );
    assert_eq!(
        Command::new(bin_path("x"))
            .args(["build", pick_dir.to_str().unwrap(), "--exe", dup2.to_str().unwrap()])
            .status()
            .unwrap()
            .code(),
        Some(0)
    );
    assert_eq!(
        fs::read(&dup1).unwrap(),
        fs::read(&dup2).unwrap(),
        "rt-03 A9 两次生成的程序文件应逐字节一致"
    );

    // --- A10: 含空格和汉字的路径构建并运行 ---
    let cn_dir = dir.join("带 空格的示例");
    fs::create_dir_all(&cn_dir).unwrap();
    let cn_exe = cn_dir.join(format!("挑 字{exe_suffix}"));
    let r_a10 = Command::new(bin_path("x"))
        .args(["build", pick_dir.to_str().unwrap(), "--exe", cn_exe.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_a10.status.code(), Some(0), "rt-03 A10 构建失败: {}", String::from_utf8_lossy(&r_a10.stderr));
    let mut c10 = Command::new(&cn_exe)
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut s = c10.stdin.take().unwrap();
        s.write_all(b"cat ok\ndog\n").unwrap();
    }
    let o10 = c10.wait_with_output().unwrap();
    assert_eq!(o10.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&o10.stdout), "cat ok\n");

    let _ = fs::remove_dir_all(&dir);
}
