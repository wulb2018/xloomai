//! R1 A1–A7 运行时测试：ABI 与镜像、依赖、接口、效应/拆出、分步激活、换线事务、xhost。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use x_runtime::{Change, Event, LoaderKind, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn image(name: &str) -> PathBuf {
    let p = workspace_root()
        .join("target")
        .join("r1-regression")
        .join("target")
        .join("debug")
        .join(name);
    assert!(
        p.exists(),
        "缺少参考镜像 {}，请先运行 .\\runtime\\rebuild-r1.ps1",
        p.display()
    );
    p
}

fn xhost_bin() -> PathBuf {
    let exe = format!("xhost{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(&exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_r1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- R1 A1: ABI 与镜像 ---

#[test]
fn r1_a1_both_loaders_accept_valid_v4_image() {
    let kinds: &[LoaderKind] = if cfg!(windows) {
        &[LoaderKind::Mapped, LoaderKind::System]
    } else {
        // PL6: Linux 上 LoaderKind::System 返回说明只能在 Windows 上使用的错误，之后默认映射器仍可用
        let err = match Runtime::with_loader(LoaderKind::System) {
            Err(e) => e,
            Ok(rt) => rt
                .weave(&image("counter_v1.xs"))
                .expect_err("Linux 上 LoaderKind::System 织入应返回错误"),
        };
        assert!(
            err.contains("Windows") || err.contains("windows"),
            "错误应说明只能在 Windows 上使用，实际: {err}"
        );
        &[LoaderKind::Mapped]
    };
    for &kind in kinds {
        let rt = Runtime::with_loader(kind).unwrap();
        assert_eq!(rt.loader(), kind);
        let id = rt.weave(&image("counter_v1.xs")).unwrap();
        assert_eq!(rt.state(id), Some(State::Active));
        assert_eq!(rt.call_tool("counter.get", 0), Some(0));
        rt.unweave_all();
        assert_eq!(rt.strand_count(), 0);
    }
}

#[test]
fn r1_a1_mapper_rejects_malformed_images_and_recovers() {
    let rt = Runtime::with_loader(LoaderKind::Mapped).unwrap();
    let dir = temp_dir("a1_malformed");

    // 1. 截断文件
    let trunc = dir.join("trunc.xs");
    fs::write(&trunc, b"MZ\x90\x00").unwrap();
    assert!(rt.weave(&trunc).is_err(), "应拒绝截断的 PE 文件");

    // 2. 基于合法镜像篡改架构（Machine 改为 x86 0x014c）
    let mut bad_arch_bytes = fs::read(image("counter_v1.xs")).unwrap();
    let pe_off = u32::from_le_bytes(bad_arch_bytes[0x3c..0x40].try_into().unwrap()) as usize;
    bad_arch_bytes[pe_off + 4..pe_off + 6].copy_from_slice(&0x014cu16.to_le_bytes());
    let bad_arch = dir.join("bad_arch.xs");
    fs::write(&bad_arch, &bad_arch_bytes).unwrap();
    assert!(rt.weave(&bad_arch).is_err(), "应拒绝错误架构镜像");

    // 3. 篡改第一个节为同时可写可执行（IMAGE_SCN_MEM_WRITE | IMAGE_SCN_MEM_EXECUTE）
    let mut wx_bytes = fs::read(image("counter_v1.xs")).unwrap();
    let opt_size =
        u16::from_le_bytes(wx_bytes[pe_off + 20..pe_off + 22].try_into().unwrap()) as usize;
    let first_sec = pe_off + 24 + opt_size;
    let chars_off = first_sec + 36;
    let mut chars = u32::from_le_bytes(wx_bytes[chars_off..chars_off + 4].try_into().unwrap());
    chars |= 0x8000_0000 | 0x2000_0000;
    wx_bytes[chars_off..chars_off + 4].copy_from_slice(&chars.to_le_bytes());
    let wx = dir.join("wx.xs");
    fs::write(&wx, &wx_bytes).unwrap();
    assert!(rt.weave(&wx).is_err(), "应拒绝同时可写可执行的节");

    // 拒绝后仍能正常加载合法镜像
    let ok_id = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.state(ok_id), Some(State::Active));
    assert_eq!(rt.call_tool("counter.get", 0), Some(0));

    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- R1 A2: 依赖到达及撤走 ---

#[test]
fn r1_a2_dependency_order_reactivation_and_reverse_deactivation() {
    let rt = Runtime::new().unwrap();

    // 先织入消费方：缺少必需依赖保持 Inactive
    let bumper_id = rt.weave(&image("bumper.xs")).unwrap();
    assert_eq!(rt.state(bumper_id), Some(State::Inactive));

    // 织入提供方：消费方自动激活
    let counter_id = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.state(counter_id), Some(State::Active));
    assert_eq!(rt.state(bumper_id), Some(State::Active));
    assert_eq!(rt.call_tool("counter.get", 0), Some(1000));

    // 拆出提供方：消费方先于提供方完成撤销，并回到 Inactive
    rt.clear_events();
    rt.unweave(counter_id);
    assert_eq!(rt.state(bumper_id), Some(State::Inactive));

    let events = rt.events();
    let deact_names: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::Deactivated { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        deact_names,
        vec!["bumper", "counter"],
        "消费方必须先于提供方完成撤销"
    );

    // 重新满足依赖后自动再次激活
    let _counter2 = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.state(bumper_id), Some(State::Active));
    assert_eq!(rt.call_tool("counter.get", 0), Some(1000));

    rt.unweave_all();
}

#[test]
fn r1_a2_optional_dependency_and_hard_cycle() {
    let rt = Runtime::new().unwrap();

    // 可选依赖：没有 counter 时 gauge 也能激活
    let gauge_id = rt.weave(&image("gauge.xs")).unwrap();
    assert_eq!(rt.state(gauge_id), Some(State::Active));

    // 硬依赖环：cyc_a 与 cyc_b 互相必需，织入第二个时拒绝依赖环
    let _a = rt.weave(&image("cyc_a.xs")).unwrap();
    let b_err = rt.weave(&image("cyc_b.xs")).unwrap_err();
    assert!(b_err.contains("dependency cycle"), "应拒绝硬依赖环，实际: {b_err}");

    rt.unweave_all();
}

// --- R1 A3: 接口兼容性与违规 ---

#[test]
fn r1_a3_interface_width_subtyping_drift_and_liar() {
    // 1. 尾部扩展（更宽满足更窄）：counter_plus 满足 bumper
    {
        let rt = Runtime::new().unwrap();
        let c = rt.weave(&image("counter_plus.xs")).unwrap();
        let b = rt.weave(&image("bumper.xs")).unwrap();
        let r = rt.weave(&image("resetter.xs")).unwrap();
        assert_eq!(rt.state(c), Some(State::Active));
        assert_eq!(rt.state(b), Some(State::Active));
        assert_eq!(rt.state(r), Some(State::Active));
        rt.unweave_all();
    }

    // 2. 反方向（更窄不能满足更宽）：counter_v1 不能满足 resetter
    {
        let rt = Runtime::new().unwrap();
        let c = rt.weave(&image("counter_v1.xs")).unwrap();
        assert_eq!(rt.state(c), Some(State::Active));
        let err = rt.weave(&image("resetter.xs")).unwrap_err();
        assert!(err.contains("is not compatible"), "更窄接口应被拒绝，实际: {err}");
        rt.unweave_all();
    }

    // 3. 偏移/类型漂移：counter_drift 不能满足 bumper
    {
        let rt = Runtime::new().unwrap();
        let c = rt.weave(&image("counter_drift.xs")).unwrap();
        assert_eq!(rt.state(c), Some(State::Active));
        let err = rt.weave(&image("bumper.xs")).unwrap_err();
        assert!(err.contains("is not compatible"), "接口漂移应被拒绝，实际: {err}");
        rt.unweave_all();
    }

    // 4. get / provide 与声明不符：liar 触发 Violation / Failed
    {
        let rt = Runtime::new().unwrap();
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let liar_id = rt.weave(&image("liar.xs")).unwrap();
        assert_eq!(rt.state(liar_id), Some(State::Failed));
        let events = rt.events();
        assert!(
            events.iter().any(|e| matches!(e, Event::Violation { .. } | Event::Failed { .. })),
            "liar 应产生 Violation 或 Failed 事件: {:?}",
            events
        );
        rt.unweave_all();
    }
}

// --- R1 A4: 效应、内存与拆出 ---

#[test]
fn r1_a4_unweave_cleans_region_tools_duplicate_unweave_and_repeated_cycles() {
    let rt = Runtime::new().unwrap();
    for _ in 0..8 {
        rt.clear_events();
        let c = rt.weave(&image("counter_v1.xs")).unwrap();
        let b = rt.weave(&image("bumper.xs")).unwrap();
        assert_eq!(rt.state(c), Some(State::Active));
        assert_eq!(rt.state(b), Some(State::Active));
        assert!(rt.live_region_bytes() > 0);

        // 重复拆出同一 id 应安全无害
        rt.unweave(b);
        rt.unweave(b);
        assert_eq!(rt.call_tool("counter.get", 0), Some(0));

        rt.unweave_all();
        assert_eq!(rt.strand_count(), 0);
        assert_eq!(rt.live_region_bytes(), 0);
        assert!(rt.catalog().get("counter.get").is_none());

        let removed_unmapped: Vec<Option<bool>> = rt
            .events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Removed { unmapped, .. } => Some(unmapped),
                _ => None,
            })
            .collect();
        assert_eq!(removed_unmapped, vec![Some(true), Some(true)]);
    }
}

// --- R1 A5: 分步激活 ---

#[test]
fn r1_a5_stepper_yield_preserves_frame() {
    let rt = Runtime::new().unwrap();
    let _c = rt.weave(&image("counter_v1.xs")).unwrap();
    let s = rt.weave(&image("stepper.xs")).unwrap();
    assert_eq!(rt.state(s), Some(State::Active));

    let iters = rt
        .events()
        .into_iter()
        .filter(|e| matches!(e, Event::Iter { name, .. } if name == "stepper"))
        .count();
    assert!(iters >= 2, "stepper 应至少经过多次 YIELD/Iter，实际: {iters}");
    // stepper 累计推进 counter
    assert!(rt.call_tool("counter.get", 0).unwrap() > 0);
    rt.unweave_all();
}

#[test]
fn r1_a5_pending_cross_thread_wake_divert_and_deny() {
    // 1. 跨线程唤醒 + 未完成前不发布给 ready_user
    {
        let rt = Arc::new(Runtime::new().unwrap());
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let _g = rt.weave(&image("gate.xs")).unwrap();
        let w = rt.weave(&image("waiter.xs")).unwrap();
        let ru = rt.weave(&image("ready_user.xs")).unwrap();

        assert_eq!(rt.state(w), Some(State::Loading));
        assert_eq!(rt.state(ru), Some(State::Inactive), "未完成激活前不得发布给消费方");

        // 其他线不受 PENDING 阻塞
        let b = rt.weave(&image("bumper.xs")).unwrap();
        assert_eq!(rt.state(b), Some(State::Active));

        // 跨线程唤醒
        let tools = rt.tools();
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            tools.try_call("gate.open", 0).unwrap();
        });
        assert!(rt.run_until(Duration::from_secs(2), |r| {
            r.state(w) == Some(State::Active) && r.state(ru) == Some(State::Active)
        }));
        t.join().unwrap();
        rt.unweave_all();
    }

    // 2. 等待期间撤依赖 -> Diverted 并撤销第 0 步做的 counter.incr(100)
    {
        let rt = Runtime::new().unwrap();
        let c = rt.weave(&image("counter_v1.xs")).unwrap();
        let _g = rt.weave(&image("gate.xs")).unwrap();
        let w = rt.weave(&image("waiter.xs")).unwrap();
        assert_eq!(rt.state(w), Some(State::Loading));
        assert_eq!(rt.call_tool("counter.get", 0), Some(100));

        rt.unweave(c);
        assert_eq!(rt.state(w), Some(State::Inactive));
        assert!(rt
            .events()
            .iter()
            .any(|e| matches!(e, Event::Diverted { name, .. } if name == "waiter")));
        rt.unweave_all();
    }

    // 3. 等待中拆出 -> 撤销第 0 步效应
    {
        let rt = Runtime::new().unwrap();
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let _g = rt.weave(&image("gate.xs")).unwrap();
        let w = rt.weave(&image("waiter.xs")).unwrap();
        assert_eq!(rt.call_tool("counter.get", 0), Some(100));

        rt.unweave(w);
        assert_eq!(rt.call_tool("counter.get", 0), Some(0));
        rt.unweave_all();
    }

    // 4. 激活失败（gate.deny）-> Failed 并回滚
    {
        let rt = Runtime::new().unwrap();
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let _g = rt.weave(&image("gate.xs")).unwrap();
        let w = rt.weave(&image("waiter.xs")).unwrap();
        assert_eq!(rt.call_tool("counter.get", 0), Some(100));

        rt.call_tool("gate.deny", 0).unwrap();
        assert!(rt.run_until(Duration::from_secs(2), |r| {
            r.state(w) == Some(State::Failed)
        }));
        assert_eq!(rt.call_tool("counter.get", 0), Some(0));
        rt.unweave_all();
    }
}

// --- R1 A6: 换线事务 ---

#[test]
fn r1_a6_reweave_transaction_commit_rollback_and_precheck() {
    // 1. 单项 reweave + 多项 transaction 提交
    {
        let rt = Runtime::new().unwrap();
        let c1 = rt.weave(&image("counter_v1.xs")).unwrap();
        let b1 = rt.weave(&image("bumper.xs")).unwrap();
        assert_eq!(rt.state(c1), Some(State::Active));
        assert_eq!(rt.state(b1), Some(State::Active));

        // 预检失败：重复编号
        let c2_path = image("counter_v2.xs");
        assert!(
            rt.transaction(&[Change::Replace(c1, &c2_path), Change::Replace(c1, &c2_path)])
                .is_err(),
            "重复编号应在预检阶段失败"
        );
        assert_eq!(rt.state(c1), Some(State::Active));

        // 单项 reweave
        let c2 = rt.reweave(c1, &c2_path).unwrap();
        assert_eq!(rt.state(c2), Some(State::Active));
        assert_eq!(rt.state(b1), Some(State::Active));

        // 多项 transaction：同时把 counter_v2 -> counter_v3、bumper -> bumper_v3
        rt.clear_events();
        let c3_path = image("counter_v3.xs");
        let b3_path = image("bumper_v3.xs");
        let ids = rt
            .transaction(&[
                Change::Replace(c2, &c3_path),
                Change::Replace(b1, &b3_path),
            ])
            .unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(rt.state(ids[0]), Some(State::Active));
        assert_eq!(rt.state(ids[1]), Some(State::Active));
        assert!(rt
            .events()
            .iter()
            .any(|e| matches!(e, Event::Committed { .. })));

        rt.unweave_all();
    }

    // 2. 多项事务中某成员失败 -> 回滚、恢复旧工具
    {
        let rt = Runtime::new().unwrap();
        let c1 = rt.weave(&image("counter_v1.xs")).unwrap();
        let b1 = rt.weave(&image("bumper.xs")).unwrap();
        assert_eq!(rt.call_tool("counter.get", 0), Some(1000));

        rt.clear_events();
        let c3_path = image("counter_v3.xs");
        let bad_path = image("bumper_v3_bad.xs");
        let _ = rt.transaction(&[
            Change::Replace(c1, &c3_path),
            Change::Replace(b1, &bad_path),
        ]);
        assert!(
            rt.events()
                .iter()
                .any(|e| matches!(e, Event::RolledBack { .. })),
            "失败事务应产生 RolledBack 事件: {:?}",
            rt.events()
        );
        // 旧工具应恢复可用
        assert_eq!(rt.call_tool("counter.get", 0), Some(1000));

        rt.unweave_all();
    }
}

// --- R1 A7: xhost CLI ---

#[test]
fn r1_a7_xhost_cli_args_success_missing_dep_and_timeout() {
    let bin = xhost_bin();
    assert!(bin.exists(), "请先构建 xhost: {:?}", bin);

    // 1. --help -> 0
    let help = Command::new(&bin).arg("--help").output().unwrap();
    assert_eq!(help.status.code(), Some(0));

    // 2. 参数错误 -> 2
    let bad_arg = Command::new(&bin).args(["--wait-ms", "not_a_num"]).output().unwrap();
    assert_eq!(bad_arg.status.code(), Some(2));

    let no_arg = Command::new(&bin).output().unwrap();
    assert_eq!(no_arg.status.code(), Some(2));

    // 3. 多个输入（先消费方后提供方）-> 0，包含 Deactivated 与 unmapped: Some(true)
    let ok = Command::new(&bin)
        .arg(image("bumper.xs"))
        .arg(image("counter_v1.xs"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert_eq!(ok.status.code(), Some(0), "xhost 正常退出应为 0:\n{stdout}");
    assert!(stdout.contains("Activated"), "应输出 Activated:\n{stdout}");
    assert!(stdout.contains("Deactivated"), "应输出 Deactivated:\n{stdout}");
    assert!(
        stdout.contains("unmapped: Some(true)"),
        "应确认解除映射:\n{stdout}"
    );

    // 4. 缺少依赖 -> 1
    let missing_dep = Command::new(&bin).arg(image("bumper.xs")).output().unwrap();
    assert_eq!(missing_dep.status.code(), Some(1));

    // 5. 等待超时 -> 1
    let timeout = Command::new(&bin)
        .args(["--wait-ms", "50"])
        .arg(image("counter_v1.xs"))
        .arg(image("gate.xs"))
        .arg(image("waiter.xs"))
        .output()
        .unwrap();
    assert_eq!(timeout.status.code(), Some(1));
}
