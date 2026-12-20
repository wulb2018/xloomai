//! E1 B1–B2 端到端测试：`x build` 命令行为与 `x build` + `xhost` 端到端运行（含拆出、换线）。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}.exe");
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_e1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn with_cargo_path(cmd: &mut Command) -> &mut Command {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let cargo_bin = PathBuf::from(profile).join(".cargo").join("bin");
        let cur = std::env::var("PATH").unwrap_or_default();
        cmd.env("PATH", format!("{};{cur}", cargo_bin.display()));
    }
    cmd
}

// --- E1 B1: x build 命令 ---

#[test]
fn e1_b1_x_build_out_dir_default_dir_no_strand_errors_and_bad_args() {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("b1_cmd");

    // 1. 合法文件：--out 指定目录，生成 <单元名>.xs，库函数不单独生成 .xs
    let src = dir.join("demo.x");
    fs::write(
        &src,
        "fn helper(x: I64) -> I64 {\n    return x + 1\n}\n\n/// 线。\nstrand One @1 {\n    weave {\n        log(\"hi\")\n    }\n}\n",
    )
    .unwrap();

    let out_dir = dir.join("custom_out");
    let mut cmd = Command::new(&x);
    with_cargo_path(&mut cmd);
    let p = cmd
        .args(["build"])
        .arg(&src)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(
        p.status.code(),
        Some(0),
        "x build 应成功:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&p.stdout),
        String::from_utf8_lossy(&p.stderr)
    );
    let xs_files: Vec<_> = fs::read_dir(&out_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(xs_files, vec!["demo.One.xs"], "每根线一个 .xs，库单元不单独生成");

    // 2. 不写 --out 时放在当前工作目录的 build/
    let work_dir = dir.join("work_default");
    fs::create_dir_all(&work_dir).unwrap();
    let mut cmd2 = Command::new(&x);
    with_cargo_path(&mut cmd2);
    let p2 = cmd2
        .current_dir(&work_dir)
        .args(["build"])
        .arg(&src)
        .output()
        .unwrap();
    assert_eq!(p2.status.code(), Some(0));
    assert!(work_dir.join("build").join("demo.One.xs").exists());

    // 3. 没有线时退出码 0
    let lib_only = dir.join("libonly.x");
    fs::write(&lib_only, "fn add(a: I64, b: I64) -> I64 {\n    return a + b\n}\n").unwrap();
    let out_lib = dir.join("out_lib");
    let mut cmd3 = Command::new(&x);
    with_cargo_path(&mut cmd3);
    let p3 = cmd3
        .args(["build"])
        .arg(&lib_only)
        .args(["--out"])
        .arg(&out_lib)
        .output()
        .unwrap();
    assert_eq!(p3.status.code(), Some(0));
    assert!(!out_lib.exists() || fs::read_dir(&out_lib).unwrap().next().is_none());

    // 4. 有检查错误时退出码 1 且不生成任何镜像
    let bad_check = dir.join("bad_check.x");
    fs::write(&bad_check, "fn f() {\n    const x: I64 = \"no\"\n}\n").unwrap();
    let out_bad = dir.join("out_bad");
    let mut cmd4 = Command::new(&x);
    with_cargo_path(&mut cmd4);
    let p4 = cmd4
        .args(["build"])
        .arg(&bad_check)
        .args(["--out"])
        .arg(&out_bad)
        .output()
        .unwrap();
    assert_eq!(p4.status.code(), Some(1));
    assert!(!out_bad.exists() || fs::read_dir(&out_bad).unwrap().next().is_none());

    // 5. 有 X1101（reweave）时退出码 1 且不生成任何镜像
    let has_x1101 = dir.join("has_reweave.x");
    fs::write(
        &has_x1101,
        "/// 线。\nstrand Bad @1 {\n    fn up() {\n        reweave {\n            insert \"a.xs\"\n        }\n    }\n}\n",
    )
    .unwrap();
    let out_1101 = dir.join("out_1101");
    let mut cmd5 = Command::new(&x);
    with_cargo_path(&mut cmd5);
    let p5 = cmd5
        .args(["build"])
        .arg(&has_x1101)
        .args(["--out"])
        .arg(&out_1101)
        .output()
        .unwrap();
    assert_eq!(p5.status.code(), Some(1));
    assert!(!out_1101.exists() || fs::read_dir(&out_1101).unwrap().next().is_none());

    // 6. 参数写错时退出码 2
    let p6 = Command::new(&x).args(["build"]).output().unwrap();
    assert_eq!(p6.status.code(), Some(2));

    let _ = fs::remove_dir_all(&dir);
}

// --- E1 B2: x build + xhost 端到端运行（初始值、接口调用、act 撤销、热替换） ---

#[test]
fn e1_b2_end_to_end_build_and_xhost_call_unweave_replace() {
    let x = bin_path("x");
    let xhost = bin_path("xhost");
    assert!(x.exists() && xhost.exists(), "请先构建 x 和 xhost");

    let dir = temp_dir("b2_e2e");
    let demo = workspace_root()
        .join("runtime")
        .join("host")
        .join("demo")
        .join("counting.x");

    let mut build_cmd = Command::new(&x);
    with_cargo_path(&mut build_cmd);
    let built = build_cmd
        .args(["build"])
        .arg(&demo)
        .args(["--out"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(
        built.status.code(),
        Some(0),
        "build counting.x 失败:\n{}\n{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );

    let counter = dir.join("counting.Counter.xs");
    let double_counter = dir.join("counting.DoubleCounter.xs");
    let bumper = dir.join("counting.Bumper.xs");
    assert!(counter.exists() && double_counter.exists() && bumper.exists());

    // 1. 织入 Counter + Bumper -> get=1000 -> bump(7)=1007 -> remove Bumper -> get=7
    let run1 = Command::new(&xhost)
        .arg(&counter)
        .arg(&bumper)
        .args([
            "--call", "1.get",
            "--call", "2.bump=7",
            "--remove", "2",
            "--call", "1.get",
        ])
        .output()
        .unwrap();
    let out1 = String::from_utf8_lossy(&run1.stdout);
    assert_eq!(run1.status.code(), Some(0), "xhost run1 失败:\n{out1}\n{}", String::from_utf8_lossy(&run1.stderr));
    assert!(out1.contains("= 1000"), "预置应为 1000:\n{out1}");
    assert!(out1.contains("= 1007"), "bump(7) 应得 1007:\n{out1}");
    assert!(out1.contains("= 7"), "拆出 Bumper 后应恢复为 7:\n{out1}");

    // 2. 热替换 Counter -> DoubleCounter -> bump(3)=2006 -> remove Bumper -> get=6
    let run2 = Command::new(&xhost)
        .arg(&counter)
        .arg(&bumper)
        .args(["--replace", "1"])
        .arg(&double_counter)
        .args([
            "--call", "2.bump=3",
            "--remove", "2",
            "--call", "1.get",
        ])
        .output()
        .unwrap();
    let out2 = String::from_utf8_lossy(&run2.stdout);
    assert_eq!(run2.status.code(), Some(0), "xhost run2 失败:\n{out2}\n{}", String::from_utf8_lossy(&run2.stderr));
    assert!(out2.contains("Committed"), "热替换应出现 Committed:\n{out2}");
    assert!(out2.contains("= 2006"), "DoubleCounter 下 bump(3) 应得 2006:\n{out2}");
    assert!(out2.contains("= 6"), "拆出 Bumper 后应剩 6:\n{out2}");

    let _ = fs::remove_dir_all(&dir);
}
