//! I2 RW1–RW7 跨平台测试（语言侧）：reweave 写法/类型/签名/位置、last_failure、Unit 值 ()、x tools effects 与 XIR 降级。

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

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_i2_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn i2_rw1_to_rw7_check_tools_and_lower() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("rw_all");

    // 1. RW1 + RW2 + RW5 + RW6 + RW7: spec/examples/upgrade.x 的 x check、x tools、x lower(0.2 过 / 0.1 报 X1101)
    let upg = workspace_root().join("spec").join("examples").join("upgrade.x");
    let chk = Command::new(&x).args(["check"]).arg(&upg).output().unwrap();
    assert_eq!(chk.status.code(), Some(0), "upgrade.x check 失败:\n{}", String::from_utf8_lossy(&chk.stderr));

    let tools_out = Command::new(&x).args(["tools"]).arg(&upg).output().unwrap();
    let tstdout = String::from_utf8_lossy(&tools_out.stdout);
    assert_eq!(tools_out.status.code(), Some(0));
    assert!(tstdout.contains("\"reweave\""), "RW2: x tools effects 应包含 reweave:\n{tstdout}");

    let out02 = dir.join("out02");
    let l02 = Command::new(&x).args(["lower"]).arg(&upg).args(["--out"]).arg(&out02).output().unwrap();
    assert_eq!(l02.status.code(), Some(0));
    assert_eq!(Command::new(&x).args(["xir"]).arg(&out02).output().unwrap().status.code(), Some(0));

    let out01 = dir.join("out01");
    let l01 = Command::new(&x).args(["lower", "--xir", "0.1"]).arg(&upg).args(["--out"]).arg(&out01).output().unwrap();
    assert_ne!(l01.status.code(), Some(0));
    let l01_msg = format!("{}{}", String::from_utf8_lossy(&l01.stdout), String::from_utf8_lossy(&l01.stderr));
    assert!(l01_msg.contains("X1101"), "RW6: --xir 0.1 应报 X1101:\n{l01_msg}");

    // 2. RW6: spec/xir-examples/reweave.xir 往返与 0.1 X1013
    let rw_xir = fs::read_to_string(workspace_root().join("spec").join("xir-examples").join("reweave.xir")).unwrap();
    let (u, ds) = x_xir::check(&rw_xir);
    assert!(ds.is_empty(), "reweave.xir 校验失败: {ds:?}");
    let printed = x_xir::print(&u);
    assert!(x_xir::check(&printed).1.is_empty(), "reweave.xir 打印往返失败");
    let rw01 = rw_xir.replace("xir 0.2", "xir 0.1");
    assert!(x_xir::check(&rw01).1.iter().any(|d| d.code == "X1013"), "0.1 写 host.reweave 应报 X1013");

    // 3. RW1+RW2+RW3+RW4+RW7 各类诊断检查
    let expect_code = |name: &str, code: &str, src: &str| {
        let f = dir.join(format!("{name}.x"));
        fs::write(&f, src).unwrap();
        let res = Command::new(&x).args(["check"]).arg(&f).output().unwrap();
        let combined = format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr));
        assert!(combined.contains(code), "{name}: 期望 {code}，实际:\n{combined}");
    };

    // RW1: 不处理 Result 报 X0353；路径不是 String 报 X0320；块里两个 replace self 报 X0032
    expect_code("rw1_x0353", "X0353", "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        reweave {\n            replace self with \"a.xs\"\n        }\n    }\n}\n");
    expect_code("rw1_x0320", "X0320", "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        const r = reweave {\n            replace self with 123\n        }\n        log(\"\\{r}\")\n    }\n}\n");
    expect_code("rw1_x0032", "X0032", "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        const r = reweave {\n            replace self with \"a.xs\"\n            replace self with \"b.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n");

    // RW2: 缺 uses reweave 报 X0441；接口成员写 uses reweave 报 X0443
    expect_code("rw2_x0441", "X0441", "/// s\nstrand S @1 {\n    /// t\n    tool t() {\n        const r = reweave {\n            replace self with \"a.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n");
    expect_code("rw2_x0443", "X0443", "/// i\ninterface I @1 {\n    fn f() uses reweave\n}\n");

    // RW3: weave / lambda / together 里写 reweave 报 X0442；顶层函数报 X0170
    expect_code("rw3_weave", "X0442", "/// s\nstrand S @1 {\n    weave {\n        const r = reweave {\n            replace self with \"a.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n");
    expect_code("rw3_top", "X0170", "fn f() uses reweave {\n    const r = reweave {\n        replace self with \"a.xs\"\n    }\n    log(\"\\{r}\")\n}\n");

    // RW4: replace 不存在的依赖报 X0170；存在的依赖通过 check 但 lower 报 X1101
    expect_code("rw4_missing", "X0170", "/// s\nstrand S @1 {\n    /// t\n    tool t() uses reweave {\n        reweave {\n            retire ghost\n        }\n    }\n}\n");
    let rw4_dep = dir.join("rw4_dep.x");
    fs::write(&rw4_dep, "/// i\ninterface I @1 {\n    fn ping() -> I64\n}\n/// s\nstrand S @1 {\n    need dep: I@1\n    /// t\n    tool t() uses reweave {\n        reweave {\n            retire dep\n        }\n    }\n}\n").unwrap();
    assert_eq!(Command::new(&x).args(["check"]).arg(&rw4_dep).output().unwrap().status.code(), Some(0));
    let l_dep = Command::new(&x).args(["lower"]).arg(&rw4_dep).args(["--out"]).arg(dir.join("out_dep")).output().unwrap();
    let msg_dep = format!("{}{}", String::from_utf8_lossy(&l_dep.stdout), String::from_utf8_lossy(&l_dep.stderr));
    assert!(msg_dep.contains("X1101"), "RW4: retire dep 降级应报 X1101:\n{msg_dep}");

    // RW7: Unit 的值 () 合法用法 + 类型位置写 () 报 X0020 + 无返回值函数 return () 报 X0320
    let rw7_ok = dir.join("rw7_ok.x");
    fs::write(
        &rw7_ok,
        "record UBox {\n    u: Unit\n}\nfn take(u: Unit) -> Result[Unit, String] {\n    const a = ()\n    const b = UBox { u: u }\n    const xs: List[Unit] = [a, b.u]\n    log(\"\\{a},\\{xs.len()}\")\n    return ok(())\n}\n",
    )
    .unwrap();
    assert_eq!(Command::new(&x).args(["check"]).arg(&rw7_ok).output().unwrap().status.code(), Some(0));
    expect_code("rw7_type_x0020", "X0020", "fn f(u: ()) {\n    log(\"\\{u}\")\n}\n");
    expect_code("rw7_ret_x0320", "X0320", "fn f() {\n    return ()\n}\n");

    let _ = fs::remove_dir_all(&dir);
}
