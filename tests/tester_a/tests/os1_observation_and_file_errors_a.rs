//! OS1 144/153（按实例只读观测与本地授权排空 OS1L1, OS1O1, OS1O4）与 159（x_files 详细错误 OS1F1–OS1F5）测试。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use x_files::{Answer, Folder, RawCode, Request, Source, Unit};
use x_runtime::{Allow, Runtime};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_os1obs_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn os1_153_and_144_runtime_observation_isolation_and_local_drain() {
    let dir = temp_dir("obs");
    let rt_a = Runtime::new().unwrap();
    let rt_b = Runtime::new().unwrap();

    // 初始快照全 0，且 Debug 不含路径或敏感内容
    let snap0 = rt_a.resource_snapshot();
    assert_eq!(snap0.folders.open, 0);
    assert_eq!(snap0.programs.open, 0);
    assert_eq!(snap0.outbound_pending, 0);
    assert!(!snap0.net_revoked);

    // 仅给 rt_a 放行一个文件夹 -> rt_a 看到 folders.open == 1，rt_b 仍为 0（OS1O1/OS1O4）
    rt_a.allow(
        "app.S",
        "docs",
        Allow::Folder {
            dir: dir.clone(),
            can_write: false,
        },
        true,
        Duration::ZERO,
    )
    .unwrap();
    let snap_a = rt_a.resource_snapshot();
    let snap_b = rt_b.resource_snapshot();
    assert_eq!(snap_a.folders.open, 1, "OS1O4 放行后 rt_a.folders.open 应为 1");
    assert_eq!(snap_b.folders.open, 0, "OS1O1 rt_b 不应看到 rt_a 的放行");

    let dbg = format!("{snap_a:?}");
    assert!(
        !dbg.contains(&dir.to_string_lossy().to_string()) && !dbg.contains("app.S") && !dbg.contains("docs"),
        "OS1O1 ResourceSnapshot Debug 不应泄露路径或键名: {dbg}"
    );

    // 144: 收回本地授权，保留 snap_a 不阻碍排空；零时限与有限时限均已排空
    let drain = rt_a.revoke_local("app.S", "docs", Duration::ZERO);
    assert!(drain.is_closed(), "OS1L1 收回后 is_closed 应为 true");
    assert!(drain.wait(Duration::from_secs(2)), "OS1L1 空闲授权排空应立即完成");
    assert!(drain.wait(Duration::ZERO), "OS1L1 重复零时限复核仍为 true");
    let snap_after = rt_a.resource_snapshot();
    assert_eq!(snap_after.folders.open, 0, "OS1O4 排空后 folders.open 应归 0");
    let _keep_snap = snap_a;

    // 153: revoke_net 后 net_revoked 为 true，rt_b 仍为 false
    rt_a.revoke_net();
    assert!(rt_a.wait_net_revoked(Duration::from_secs(2)));
    assert!(rt_a.resource_snapshot().net_revoked);
    assert!(!rt_b.resource_snapshot().net_revoked);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn os1_159_x_files_detailed_errors_and_redaction() {
    let dir = temp_dir("files159");
    let secret_name = "secret_file_xyz.txt";
    let secret_body = "TOP_SECRET_CONTENT_12345";
    fs::write(dir.join(secret_name), secret_body).unwrap();
    fs::write(dir.join(".hidden_secret"), "dot-secret").unwrap();

    let ro = Folder::open(&dir, false).unwrap();
    let rw = Folder::open(&dir, true).unwrap();

    // OS1F1 & OS1F3: 正常读、短读（到尾）、零长读 -> detail 的 requested/completed/eof_observed 准确
    let r_full = ro.perform_detailed(
        Request::Read {
            path: secret_name.into(),
            start: 0,
            len: 100,
        },
        &[],
    );
    assert_eq!(
        r_full.result,
        Ok(Answer::Bytes(secret_body.as_bytes().to_vec()))
    );
    assert_eq!(r_full.detail.unit, Unit::Bytes);
    assert_eq!(r_full.detail.requested, Some(100));
    assert_eq!(r_full.detail.completed, Some(secret_body.len() as u64));
    assert!(r_full.detail.eof_observed, "OS1F3 读到文件尾 eof_observed 应为 true");
    assert!(r_full.detail.failure.is_none());

    let r_zero = ro.perform_detailed(
        Request::Read {
            path: secret_name.into(),
            start: 0,
            len: 0,
        },
        &[],
    );
    assert_eq!(r_zero.result, Ok(Answer::Bytes(vec![])));
    assert!(!r_zero.detail.eof_observed, "OS1F3 零长读不证明 EOF");

    // OS1F2 & OS1F5: 策略拒绝（只读放行写 / 点文件）为 Source::Policy + RawCode::Absent
    let r_policy = ro.perform_detailed(
        Request::Write {
            path: secret_name.into(),
            data: b"overwrite".to_vec(),
        },
        &[],
    );
    let legacy_policy = ro.perform(
        Request::Write {
            path: secret_name.into(),
            data: b"overwrite".to_vec(),
        },
        &[],
    );
    assert_eq!(r_policy.result, legacy_policy, "OS1F1 详细入口与兼容入口结果必须一致");
    let cause_p = r_policy.detail.failure.expect("策略拒绝应有 failure");
    assert_eq!(cause_p.source, Source::Policy, "OS1F2 只读拒绝来源应为 Policy");
    assert_eq!(cause_p.raw, RawCode::Absent, "OS1F2 策略拒绝无系统原始码");

    let r_dot = rw.perform_detailed(Request::ReadText(".hidden_secret".into()), &[]);
    assert_eq!(r_dot.detail.failure.unwrap().source, Source::Policy);

    // OS1F2: 真实系统错误（缺失文件）为 Source::System + RawCode::Present
    let r_miss = ro.perform_detailed(Request::ReadText("no_such_file_999.txt".into()), &[]);
    let legacy_miss = ro.perform(Request::ReadText("no_such_file_999.txt".into()), &[]);
    assert_eq!(r_miss.result, legacy_miss);
    let cause_m = r_miss.detail.failure.expect("缺失文件应有 failure");
    assert_eq!(cause_m.source, Source::System, "OS1F2 缺失文件来源应为 System");
    assert!(matches!(cause_m.raw, RawCode::Value { .. }), "OS1F2 真实系统错误应带原始码: {cause_m:?}");

    // OS1F5: Detail 的 Debug 输出绝不含路径、文件名、文件内容或系统错误文字
    for d in [r_full.detail, r_policy.detail, r_dot.detail, r_miss.detail] {
        let dbg = format!("{d:?}");
        assert!(
            !dbg.contains(secret_name)
                && !dbg.contains(secret_body)
                && !dbg.contains(".hidden_secret")
                && !dbg.contains("no_such_file_999"),
            "OS1F5 Detail Debug 不得泄露路径或内容: {dbg}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
