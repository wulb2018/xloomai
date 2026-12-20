//! W1 V11（等待格与 hold 配对）与 V13（默认 0.2/v6 vs 0.1/v5 端到端撤销与草稿）测试。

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
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_w1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- V11: 等待格、host.sleep/trial_undo cell、hold/hold_end 各路径配对、0.1 无 hold ---

#[test]
fn v11_wait_cells_trial_undo_and_hold_end_on_all_exits() {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("v11");
    let file = dir.join("v11_demo.x");
    let src = r#"choice E {
    bad
}

/// 线。
strand HoldExits @1 {
    var n: I64 = 0

    fn may_fail(flag: Bool) -> Result[I64, E] {
        if flag {
            return err(E.bad)
        }
        return ok(1)
    }

    weave {
        trial {
            hold {
                set n = 1
                wait 5ms
                require n > 10
            }
        } otherwise {
            set n = 2
        }
    }

    /// 覆盖 return、?、break、continue 离开 hold。
    tool run(flag: Bool) -> Result[I64, E] {
        for i in 0..4 {
            hold {
                wait 1ms
                if i == 1 {
                    continue
                }
                if i == 2 {
                    break
                }
                const v = may_fail(flag)?
                if v > 10 {
                    return ok(v)
                }
            }
        }
        return ok(n)
    }
}
"#;
    fs::write(&file, src).unwrap();

    // 1. 默认（0.2）：应有 host.sleep(..., cell)、host.trial_undo(..., cell)、host.hold / host.hold_end，且无 host.timer
    let out2 = Command::new(&x).args(["lower"]).arg(&file).output().unwrap();
    assert_eq!(
        out2.status.code(),
        Some(0),
        "lower 0.2 失败:\n{}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let t2 = String::from_utf8_lossy(&out2.stdout);
    assert!(t2.contains("xir 0.2"), "{t2}");
    assert!(!t2.contains("host.timer"), "0.2 状态机不应使用 host.timer:\n{t2}");
    assert!(t2.contains("host.sleep "), "wait 应生成 host.sleep:\n{t2}");
    assert!(t2.contains("host.trial_undo "), "trial 失败应生成 host.trial_undo:\n{t2}");
    assert!(t2.contains("host.hold\n") && t2.contains("host.hold_end\n"), "应生成 host.hold 与 host.hold_end:\n{t2}");
    let hold_count = t2.matches("host.hold\n").count();
    let end_count = t2.matches("host.hold_end\n").count();
    assert!(
        end_count >= hold_count + 3,
        "return/?/break/continue/require 离开 hold 前都应有 host.hold_end (hold={hold_count}, end={end_count}):\n{t2}"
    );

    // 2. --xir 0.1：hold 降成普通块，不出现 host.hold / host.hold_end
    let out1 = Command::new(&x)
        .args(["lower"])
        .arg(&file)
        .args(["--xir", "0.1"])
        .output()
        .unwrap();
    assert_eq!(out1.status.code(), Some(0));
    let t1 = String::from_utf8_lossy(&out1.stdout);
    assert!(t1.contains("xir 0.1"));
    assert!(!t1.contains("host.hold"), "0.1 下不应有 host.hold:\n{t1}");

    let _ = fs::remove_dir_all(&dir);
}

// --- V13: 默认 0.2(v6) 与 --xir 0.1(v5) 端到端撤销与草稿工具结果一致 ---

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
#[test]
fn v13_default_v02_and_v01_end_to_end_undo_act_trial_and_waiting_draft() {
    let x = bin_path("x");
    let xhost = bin_path("xhost");
    assert!(x.exists() && xhost.exists(), "请先构建 x 和 xhost");

    let src = r#"/// 计数接口。
interface Vault @1 {
    fn get() -> I64
    fn add(by: I64) -> I64
}

/// 存储线。
strand Bank @1 {
    /// 暴露接口。
    give vault: Vault@1
    var total: I64 = 0

    weave {
        provide vault = self
    }

    fn get() -> I64 {
        return total
    }

    fn add(by: I64) -> I64 {
        set total = total + by
        return total
    }

    /// 读余额。
    tool balance() -> I64 {
        return total
    }
}

/// 消费方：织入时 do..undo 调依赖 + 本地 act backward 调依赖 + trial 回滚/保留 + 等待草稿。
strand Client @1 {
    need vault: Vault@1

    act deposit(n: I64) {
        forward {
            log("\{vault.add(n)}")
        }
        backward {
            log("\{vault.add(0 - n)}")
        }
    }

    weave {
        do vault.add(100) undo vault.add(-100)
        trial {
            do deposit(50)
            require false
        } otherwise {
            log("reverted_50")
        }
        trial {
            do deposit(25)
            require true
        }
    }

    /// 读当前余额。
    tool check_bal() -> I64 {
        return vault.get()
    }
}
"#;

    for (tag, xir_flag) in [("v02_default", None), ("v01_compat", Some("0.1"))] {
        let dir = temp_dir(&format!("v13_{tag}"));
        let file = dir.join("v13_e2e.x");
        fs::write(&file, src).unwrap();

        let out_dir = dir.join("out");
        let mut cmd = Command::new(&x);
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let cargo_bin = PathBuf::from(profile).join(".cargo").join("bin");
            let cur = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{};{cur}", cargo_bin.display()));
        }
        cmd.args(["build"]).arg(&file).args(["--out"]).arg(&out_dir);
        if let Some(v) = xir_flag {
            cmd.args(["--xir", v]);
        }
        let built = cmd.output().unwrap();
        assert_eq!(
            built.status.code(),
            Some(0),
            "build ({tag}) 失败:\n{}\n{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );

        let bank = out_dir.join("v13_e2e.Bank.xs");
        let client = out_dir.join("v13_e2e.Client.xs");
        let run = Command::new(&xhost)
            .arg(&bank)
            .arg(&client)
            .args([
                "--call", "1.balance",
                "--call", "2.check_bal",
                "--remove", "2",
                "--call", "1.balance",
            ])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert_eq!(
            run.status.code(),
            Some(0),
            "xhost ({tag}) 失败:\n{stdout}\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
        // 100 (do..undo) + 25 (kept trial) = 125；失败 trial 的 50 已回滚；拆出 Client 后回到 0！
        assert!(stdout.contains("1.balance = 125"), "({tag}) 应为 125:\n{stdout}");
        assert!(stdout.contains("2.check_bal = 125"), "({tag}) 应为 125:\n{stdout}");
        assert!(stdout.contains("1.balance = 0"), "({tag}) 拆出 Client 后应复原为 0:\n{stdout}");

        let _ = fs::remove_dir_all(&dir);
    }
}
